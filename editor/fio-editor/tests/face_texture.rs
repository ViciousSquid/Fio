//! The Surface Inspector's operations, Autocaulk and the Decal tool's
//! arithmetic against the Python editor
//! (`diff/python/emit_face_texture_fixtures.py` ->
//! `tests/diff/fixtures/face_texture`), and the undo steps a burst makes.

use fio_editor::decal_edit::{self, Frame, HandleId};
use fio_editor::face_texture::{self as ft, Steps};
use fio_editor::{Command, Editor, Outcome, ViewKind};
use fio_json::{Map, Value};
use fio_math::DVec3;

fn fixture() -> Value {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/diff/fixtures/face_texture/cases.json");
    fio_json::parse_bytes(&std::fs::read(p).unwrap()).unwrap()
}

fn nums(v: &Value) -> Vec<f64> {
    let a = v.as_array().unwrap();
    a.iter().map(|v| v.as_f64().unwrap()).collect()
}

fn pair(v: &Value) -> (f64, f64) {
    let v = nums(v);
    (v[0], v[1])
}

fn f(v: &Value, k: &str) -> f64 {
    v.get(k).unwrap().as_f64().unwrap()
}

/// Equal but for the last bits of a float (Python solves an angled brush's
/// corners with NumPy).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Object(a), Value::Object(b)) => {
            a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w)))
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| same(a, b))
        }
        (Value::Int(_) | Value::Float(_), Value::Int(_) | Value::Float(_)) => {
            let (a, b) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            (a - b).abs() <= 1e-9 * a.abs().max(1.0)
        }
        _ => a == b,
    }
}

fn plain(rec: &Map) -> Value {
    let kept = rec.iter().filter(|(k, _)| !k.starts_with('_'));
    let mut out = Map::new();
    for (k, v) in kept {
        out.insert(k.clone(), v.clone());
    }
    Value::Object(out)
}

#[test]
fn a_faces_mapping_reads_and_changes_as_in_python() {
    let fx = fixture();
    let cases = fx.get("faces").unwrap().as_array().unwrap();
    assert!(cases.len() > 20);
    for case in cases {
        let rec = case.get("brush").unwrap().as_object().unwrap();
        let face = case.get("face").unwrap().as_str().unwrap();
        let size = pair(case.get("texture_size").unwrap());
        let what = |op: &str| format!("{} {face}: {op}", rec.get("id").unwrap().as_str().unwrap());
        let extent = ft::face_extent(rec, face);
        assert!(
            same(
                &fio_geometry::py::pval(extent.0, extent.1),
                case.get("extent").unwrap()
            ),
            "{}: {extent:?}",
            what("extent")
        );
        let t = ft::get_transform(rec, face, Some(size));
        let want = case.get("get").unwrap();
        assert_eq!(
            t.texture.as_deref(),
            want.get("texture").and_then(Value::as_str)
        );
        assert_eq!(t.natural, want.get("natural").unwrap().truthy());
        assert_eq!(t.shift, pair(want.get("shift").unwrap()));
        assert_eq!(t.angle, f(want, "angle"));
        assert!(
            same(
                &fio_geometry::py::pval(t.scale.0, t.scale.1),
                want.get("scale").unwrap()
            ),
            "{}",
            what("get")
        );
        let check = |op: &str, change: &dyn Fn(&mut Map)| {
            let mut out = rec.clone();
            change(&mut out);
            let (got, want) = (plain(&out), case.get(op).unwrap());
            assert!(
                same(&got, want),
                "{}\n got {}\nwant {}",
                what(op),
                fio_json::dumps_compact(&got),
                fio_json::dumps_compact(want)
            );
        };
        check("fit", &|b| ft::apply_fit(b, face, (2.0, 1.5)));
        check("natural", &|b| ft::apply_natural(b, face, size));
        check("axial", &|b| ft::apply_axial(b, face, size));
        check("flip", &|b| ft::flip(b, face, true, false));
        let steps = Steps {
            shift: (0.125, 0.25),
            scale: (0.5, 0.0),
            angle: 45.0,
        };
        check("grid", &|b| ft::match_grid(b, face, &steps));
        check("turn", &|b| {
            ft::turn(b, face, -90.0);
        });
    }
}

fn editor(brushes: &Value) -> Editor {
    let mut level = Map::new();
    level.insert("brushes", brushes.clone());
    level.insert("things", Value::Array(Vec::new()));
    Editor::load_doc(
        &Value::Object(level),
        fio_editor::default_registry(None),
        fio_entities::EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap()
}

#[test]
fn autocaulk_hides_the_faces_python_hides_in_one_step() {
    let fx = fixture();
    let case = fx.get("caulk").unwrap();
    let mut ed = editor(case.get("before").unwrap());
    let before = ed.world.brushes.records.clone();
    let said = ed.apply(&Command::Autocaulk);
    let toast = case.get("toast").unwrap().as_str().unwrap();
    assert_eq!(said, Outcome::Toast(Ok(toast.into())));
    for (got, want) in ed
        .world
        .brushes
        .records
        .iter()
        .zip(case.get("after").unwrap().as_array().unwrap())
    {
        let id = want.get("id").unwrap();
        assert_eq!(got.get("textures"), want.get("textures"), "{id:?}");
        assert_eq!(got.get("colour"), want.get("colour"), "{id:?}");
    }
    assert_eq!(ed.history.undo_len(), 1);
    ed.undo();
    assert_eq!(ed.world.brushes.records, before);
}

#[test]
fn a_decal_is_thrown_outlined_and_resized_as_in_python() {
    let fx = fixture();
    for case in fx.get("decals").unwrap().as_array().unwrap() {
        let v3 = |k: &str| {
            let v = nums(case.get(k).unwrap());
            DVec3::new(v[0], v[1], v[2])
        };
        let near = |a: f64, b: f64, tol: f64| assert!((a - b).abs() <= tol, "{a} {b}");
        let (yaw, pitch) = decal_edit::orientation_from_normal(v3("normal"));
        near(yaw, f(case, "yaw"), 1e-9);
        near(pitch, f(case, "pitch"), 1e-9);
        let mut props = Map::new();
        for (k, v) in [
            ("width", 120.0),
            ("height", 50.0),
            ("depth", 32.0),
            ("yaw", yaw),
            ("pitch", pitch),
            ("roll", f(case, "roll")),
        ] {
            props.insert(k, Value::Float(v));
        }
        let throw = decal_edit::throw(&props);
        near((throw - v3("throw")).length(), 0.0, 1e-9);
        let pos = v3("pos");
        let frame = Frame::of(pos, &props).unwrap();
        assert!(frame.contains(pos + throw * 15.9) && !frame.contains(pos + throw * 16.1));
        for view in case.get("views").unwrap().as_array().unwrap() {
            let axes = pair(view.get("axes").unwrap());
            let kind = ViewKind::ALL
                .into_iter()
                .find(|v| {
                    let (a, b) = v.axes();
                    (a as f64, b as f64) == axes
                })
                .unwrap();
            // Python's box is float32: a few 1e-5 of a unit.
            const TOL: f64 = 1e-4;
            let outline = decal_edit::outline(&frame, kind);
            for (a, b) in outline
                .iter()
                .zip(view.get("outline").unwrap().as_array().unwrap())
            {
                let b = pair(b);
                near(a[0], b.0, TOL);
                near(a[1], b.1, TOL);
            }
            let handles = decal_edit::handles(&frame, kind);
            let want = view.get("handles").unwrap().as_array().unwrap();
            assert_eq!(handles.len(), want.len());
            for ((id, at), w) in handles.iter().zip(want) {
                let w = w.as_array().unwrap();
                assert_eq!(["width", "height"][id.axis], w[0].as_str().unwrap());
                assert_eq!(id.sign, w[1].as_f64().unwrap());
                near(at[0], pair(&w[2]).0, TOL);
                near(at[1], pair(&w[2]).1, TOL);
                assert_eq!(decal_edit::handle_at(&frame, kind, *at, 1.0), Some(*id));
            }
            for d in view.get("drags").unwrap().as_array().unwrap() {
                let id = HandleId {
                    axis: (d.get("key").unwrap().as_str() == Some("height")) as usize,
                    sign: f(d, "sign"),
                };
                let cursor = pair(d.get("cursor").unwrap());
                let (p, w, h) = decal_edit::resize(
                    &frame,
                    id,
                    [cursor.0, cursor.1],
                    kind,
                    d.get("grid").unwrap().as_f64(),
                    d.get("aspect").unwrap().truthy(),
                )
                .unwrap();
                near(w, f(d, "width"), 1e-3);
                near(h, f(d, "height"), 1e-3);
                let at = nums(d.get("pos").unwrap());
                near((p - DVec3::new(at[0], at[1], at[2])).length(), 0.0, 1e-3);
            }
        }
    }
}

fn shift_east(ed: &Editor, v: f64) -> Vec<Command> {
    let mut rec = ed.world.brushes.records[0].clone();
    ft::set_transform(
        &mut rec,
        "east",
        &ft::Set {
            shift: Some((v, 0.0)),
            ..Default::default()
        },
    );
    vec![Command::SetBrushRecord {
        brush: ed.world.brushes.handle(0),
        label: "Texture".into(),
        record: rec,
    }]
}

fn turn(ed: &mut Editor, run: u64, v: f64) {
    let commands = shift_east(ed, v);
    ed.apply(&Command::Burst {
        run,
        label: "Texture".into(),
        commands,
    });
}

fn shift(ed: &Editor) -> f64 {
    ft::get_transform(&ed.world.brushes.records[0], "east", None)
        .shift
        .0
}

#[test]
fn a_run_of_edits_is_one_step_until_something_comes_between() {
    let fx = fixture();
    let mut ed = editor(fx.get("caulk").unwrap().get("before").unwrap());
    for v in [1.0, 2.0, 3.0] {
        turn(&mut ed, 7, v);
    }
    assert_eq!(ed.history.undo_len(), 1);
    // Another run, another step.
    turn(&mut ed, 8, 4.0);
    assert_eq!(ed.history.undo_len(), 2);
    ed.undo();
    assert_eq!(shift(&ed), 3.0);
    ed.undo();
    assert_eq!(shift(&ed), 0.0);
    ed.redo();
    assert_eq!(shift(&ed), 3.0);
    // Undone and gone on with: a step of its own.
    ed.undo();
    turn(&mut ed, 7, 5.0);
    assert_eq!((ed.history.undo_len(), ed.history.redo_len()), (1, 0));
    // An edit that changes nothing makes no step.
    turn(&mut ed, 9, 5.0);
    assert_eq!(ed.history.undo_len(), 1);
}

#[test]
fn only_a_brush_clip_on_every_side_becomes_a_plain_one() {
    let mut rec = Map::new();
    rec.insert("is_door", Value::Bool(true));
    let mut textures = Map::new();
    for t in fio_geometry::faces::FACE_TAGS {
        textures.insert(t, Value::Str("tools/clip.jpg".into()));
    }
    textures.insert("top", Value::Str("Dev/512.jpg".into()));
    rec.insert("textures", Value::Object(textures));
    assert_eq!(ft::settle_clip(&mut rec), None);
    assert!(rec.get("is_door").is_some());
    let clip = ft::Set {
        texture: Some("tools/clip.jpg".into()),
        ..Default::default()
    };
    ft::set_transform(&mut rec, "top", &clip);
    assert_eq!(
        ft::settle_clip(&mut rec).as_deref(),
        Some("Brush is a clip brush now -- always solid, unseen in Play: dropped door")
    );
    assert!(rec.get("is_door").is_none());
}

//! Lights that follow a picture, against Python's (`tests/diff/fixtures/texture_light`,
//! written by `diff/python/emit_texture_light_fixtures.py`).

use fio_json::{dumps_compact, Value};
use fio_sim::texture_light::{gain_of, measure, region_of, tinted, Region, TextureLights};
use fio_sim::writes::WriteLog;

fn fixture() -> Value {
    let p = fio_diff::workspace_root().join("tests/diff/fixtures/texture_light/cases.json");
    fio_json::parse_bytes(&std::fs::read(p).unwrap()).unwrap()
}

fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).unwrap().as_array().unwrap()
}

fn numbers<const N: usize>(v: &Value) -> [f64; N] {
    let a = v.as_array().unwrap();
    std::array::from_fn(|i| a[i].as_f64().unwrap())
}

fn root() -> std::path::PathBuf {
    fio_sim::assets::default_project_root()
}

#[test]
fn pictures_have_pythons_colours_and_times() {
    let doc = fixture();
    let cases = list(&doc, "pictures");
    let wants: Vec<(String, Option<Region>)> = cases
        .iter()
        .map(|c| {
            let c = c.as_array().unwrap();
            (c[0].as_str().unwrap().to_string(), (!c[1].is_null()).then(|| numbers(&c[1])))
        })
        .collect();
    let got = measure(&mut fio_sim::assets::Assets::new(&root()), &wants);
    for ((case, want), got) in cases.iter().zip(&wants).zip(got) {
        let case = case.as_array().unwrap();
        let Some(got) = got else {
            assert!(case[2].is_null(), "{want:?} not read");
            continue;
        };
        let ends: Vec<f64> = case[2].as_array().unwrap_or_else(|| panic!("{want:?} read")).iter().map(|v| v.as_f64().unwrap()).collect();
        assert_eq!(got.ends.len(), ends.len(), "{want:?}");
        assert!(got.ends.iter().zip(&ends).all(|(a, b)| (a - b).abs() < 1e-9), "{want:?}");
        for (i, (a, b)) in got.colours.iter().zip(case[3].as_array().unwrap()).enumerate() {
            let b = numbers::<3>(b);
            let off = (0..3).map(|c| (f64::from(a[c]) - b[c]).abs()).fold(0.0, f64::max);
            assert!(off < 0.1, "{want:?} frame {i}: {a:?} for {b:?}");
        }
    }
}

#[test]
fn stored_values_and_tints_read_as_pythons() {
    let doc = fixture();
    for c in list(&doc, "tinted") {
        let c = c.as_array().unwrap();
        let frame = numbers::<3>(&c[0]).map(|v| v as f32);
        let got = tinted(frame, numbers(&c[1]), c[2].as_f64().unwrap());
        let want = numbers::<3>(&c[3]);
        assert!((0..3).all(|i| (got[i] - want[i]).abs() < 0.1001), "{c:?}: {got:?}");
    }
    for c in list(&doc, "regions") {
        let c = c.as_array().unwrap();
        assert_eq!(region_of(Some(&c[0])), (!c[1].is_null()).then(|| numbers(&c[1])), "{c:?}");
    }
    for c in list(&doc, "gains") {
        let c = c.as_array().unwrap();
        assert_eq!(gain_of(Some(&c[0])), c[1].as_f64().unwrap(), "{c:?}");
    }
}

/// The conference room's lights through a run, a save and a load.
#[test]
fn the_conference_room_follows_its_picture() {
    let doc = fixture();
    let map = fio_json::parse_bytes(&std::fs::read(root().join("maps/conference_room.json")).unwrap()).unwrap();
    let load = || {
        fio_editor::Editor::load_doc(
            &map,
            fio_editor::default_registry(None),
            fio_entities::EntityContext::deterministic(),
            || "2026-01-01T00:00:00".into(),
        )
        .unwrap()
        .world
    };
    let same = |w: &fio_world::World, want: &Value, at: &str| {
        for (r, want) in want.as_array().unwrap().iter().enumerate() {
            let got = w.things.props[r].get("colour");
            if want.is_null() {
                assert!(got.is_none_or(Value::is_null), "{at}, thing {r}");
                continue;
            }
            let (got, want) = (numbers::<3>(got.unwrap()), numbers::<3>(want));
            assert!((0..3).all(|i| (got[i] - want[i]).abs() < 0.1001), "{at}, thing {r}: {got:?} for {want:?}");
        }
    };
    let (mut w, mut log) = (load(), WriteLog::default());
    let mut lights = TextureLights::start(&w, &root());
    let followers: Vec<_> = lights.things().collect();
    assert_eq!(followers.len(), 4);
    let first = *followers.iter().min_by_key(|h| w.things.row(**h)).unwrap();
    let mut saved = Value::Null;
    for (step, want) in list(&doc, "run").iter().enumerate() {
        if step == 7 {
            lights.set_tint(first, [255.0, 128.0, 300.0]);
        }
        for _ in 0..3 {
            lights.update(&mut w, &mut log, 1.0 / 120.0);
        }
        same(&w, want, &format!("step {step}"));
        if step == 20 {
            saved = lights.snapshot(&w);
        }
    }
    assert_eq!(dumps_compact(saved.get("lights").unwrap()), dumps_compact(doc.get("saved").unwrap().get("lights").unwrap()));
    let clock = |v: &Value| v.get("clock").unwrap().as_f64().unwrap();
    assert!((clock(&saved) - clock(doc.get("saved").unwrap())).abs() < 1e-9);

    let (mut w, mut log) = (load(), WriteLog::default());
    let mut lights = TextureLights::start(&w, &root());
    lights.restore(&mut w, &mut log, Some(&saved));
    same(&w, doc.get("restored").unwrap(), "restored");
}

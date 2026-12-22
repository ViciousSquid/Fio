//! The Scene Hierarchy's names, orders and search against Python's
//! (`diff/fixtures/editor_windows/hierarchy.json`, written by
//! `diff/python/emit_editor_window_fixtures.py`).

use fio_app::hierarchy::{self, Sort};
use fio_app::mapview::{load_doc, load_world};
use fio_json::Value;
use fio_world::{ObjectRef, World};

fn fixture(name: &str) -> Value {
    let p = fio_diff::workspace_root().join("diff/fixtures/editor_windows").join(name);
    fio_json::parse_bytes(&std::fs::read(p).unwrap()).unwrap()
}

fn map(name: &str) -> World {
    let maps = fio_diff::workspace_root().parent().unwrap().join("maps");
    load_world(maps.join(name).to_str().unwrap()).unwrap()
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap()
}

#[test]
fn the_hierarchy_lists_sorts_and_finds_as_python() {
    let broken = fixture("reports.json");
    for (name, want) in fixture("hierarchy.json").as_object().unwrap().iter() {
        let w = if name.is_empty() { load_doc(broken.get("broken").unwrap()).unwrap() } else { map(name) };
        let row = |o: ObjectRef| match o {
            ObjectRef::Brush(h) => ("b", w.brushes.row(h).unwrap() as i64),
            ObjectRef::Thing(h) => ("t", w.things.row(h).unwrap() as i64),
        };
        let numbers = |v: &Value| v.as_array().unwrap().iter().map(|n| n.as_i64().unwrap()).collect::<Vec<_>>();
        for (sort, want) in Sort::ALL.into_iter().zip(want.get("orders").unwrap().as_array().unwrap()) {
            let rows = hierarchy::build(&w, sort);
            for (ours, want) in [&rows.brushes, &rows.curves, &rows.things].into_iter().zip(want.as_array().unwrap()) {
                let ours: Vec<i64> = ours.iter().map(|r| row(r.object).1).collect();
                assert_eq!(ours, numbers(want), "{name}: {sort:?}");
            }
        }
        for (i, l) in want.get("labels").unwrap().as_array().unwrap().iter().enumerate() {
            assert_eq!(hierarchy::brush_label(&w.brushes.records[i], i), text(l), "{name}");
        }
        for (needle, want) in want.get("search").unwrap().as_object().unwrap().iter() {
            let (words, whole) = needle.strip_suffix("|word").map_or((&needle[..], false), |n| (n, true));
            let ours: Vec<(&str, i64)> = hierarchy::find(&w, words, whole).into_iter().map(row).collect();
            let want: Vec<(&str, i64)> = want
                .as_array()
                .unwrap()
                .iter()
                .map(|p| (text(&p.as_array().unwrap()[0]), p.as_array().unwrap()[1].as_i64().unwrap()))
                .collect();
            assert_eq!(ours, want, "{name}: '{needle}'");
        }
    }
}

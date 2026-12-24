//! The map reports (Project Overview, Validate All Connections, HD Readiness
//! Report) against Python's (`tests/diff/fixtures/editor_windows`, written by
//! `diff/python/emit_editor_window_fixtures.py`).

use fio_app::map_reports::{self, Overview, Status};
use fio_app::mapview::{load_doc, load_world};
use fio_json::Value;
use fio_world::World;

fn fixture(name: &str) -> Value {
    let p = fio_diff::workspace_root()
        .join("tests/diff/fixtures/editor_windows")
        .join(name);
    fio_json::parse_bytes(&std::fs::read(p).unwrap()).unwrap()
}

fn root() -> std::path::PathBuf {
    fio_diff::workspace_root()
}

fn map(name: &str) -> World {
    load_world(
        fio_diff::map_file(&root().join("maps").join(name))
            .to_str()
            .unwrap(),
    )
    .unwrap()
}

fn text(v: &Value) -> &str {
    v.as_str().unwrap()
}

fn check_reports(at: &str, w: &World, want: &Value) {
    let classes = fio_editor::default_registry(Some(&root()));
    let o = Overview::of(w, &classes);
    let got = [
        ("brushes", o.brushes),
        ("things", o.things),
        ("movers", o.movers),
        ("triggers", o.triggers),
        ("portals", o.portals),
        ("lights", o.lights),
        ("dynamic_lights", o.dynamic_lights),
        ("models", o.models),
        ("monsters", o.monsters),
        ("connections", o.connections),
    ];
    for (k, n) in got {
        assert_eq!(
            Some(n as i64),
            want.get("overview").unwrap().get(k).unwrap().as_i64(),
            "{at}: {k}"
        );
    }

    let v = map_reports::validate(w);
    assert_eq!(
        Some(v.total as i64),
        want.get("total").unwrap().as_i64(),
        "{at}"
    );
    let problems: Vec<[String; 4]> = v
        .problems
        .iter()
        .map(|p| {
            [
                p.name.clone(),
                p.what.clone(),
                p.code.to_string(),
                p.message.clone(),
            ]
        })
        .collect();
    let theirs: Vec<[String; 4]> = want
        .get("problems")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|p| {
            let p = p.as_array().unwrap();
            // Rust's row shows the name before the message, so a PathNode's
            // does not say it again.
            let said = format!("PathNode '{}' ", text(&p[0]));
            let message = text(&p[3]);
            [
                text(&p[0]).into(),
                text(&p[1]).into(),
                text(&p[2]).into(),
                message.strip_prefix(&said).unwrap_or(message).into(),
            ]
        })
        .collect();
    // Python lists the missing targets first when it shows them; its data
    // is in scene order.
    let (mut a, mut b) = (problems.clone(), theirs);
    a.sort();
    b.sort();
    assert_eq!(a, b, "{at}");
    let first_other = problems
        .iter()
        .position(|p| p[2] != "missing_target")
        .unwrap_or(problems.len());
    assert!(
        problems[first_other..]
            .iter()
            .all(|p| p[2] != "missing_target"),
        "{at}"
    );

    let rows = map_reports::readiness(w, &root());
    let theirs: Vec<(&str, &str)> = want
        .get("textures")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            (
                text(&t.as_array().unwrap()[0]),
                text(&t.as_array().unwrap()[1]),
            )
        })
        .collect();
    let mut ours: Vec<(&str, &str)> = rows
        .iter()
        .filter(|r| r.2 != ["terrain"])
        .map(|r| (r.0.as_str(), r.1.key()))
        .collect();
    // A texture only an asset pack holds: Python's report calls it missing
    // though it draws it; Rust says what it is.
    let mut theirs: Vec<(&str, &str)> = theirs
        .into_iter()
        .map(|(n, s)| match rows.iter().find(|r| r.0 == n) {
            Some(r) if s == "missing" && r.1 != Status::Missing => (n, r.1.key()),
            _ => (n, s),
        })
        .collect();
    ours.sort_unstable();
    theirs.sort_unstable();
    assert_eq!(ours, theirs, "{at}");
}

#[test]
fn the_reports_say_what_pythons_say() {
    let f = fixture("reports.json");
    let w = load_doc(f.get("broken").unwrap()).unwrap();
    check_reports("broken", &w, f.get("broken_reports").unwrap());
    for (name, want) in f.get("maps").unwrap().as_object().unwrap().iter() {
        check_reports(name, &map(name), want);
    }
}

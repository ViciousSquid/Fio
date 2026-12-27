//! The map reports: Project Overview, Validate All Connections and the HD
//! Readiness Report, on a map with something of everything wrong in it.

use fio_app::map_reports::{self, Overview, Status};
use fio_app::mapview::load_doc;

#[test]
fn the_reports_count_and_say_what_is_wrong() {
    let root = fio_sim::assets::default_project_root();
    let w = load_doc(&fio_json::parse(include_str!("maps/broken.json")).unwrap()).unwrap();
    let o = Overview::of(&w, &fio_editor::default_registry(Some(&root)));
    assert_eq!(
        (o.brushes, o.things, o.movers, o.triggers, o.portals),
        (7, 11, 2, 1, 0)
    );
    assert_eq!(
        (
            o.lights,
            o.dynamic_lights,
            o.models,
            o.monsters,
            o.connections
        ),
        (3, 2, 1, 1, 14)
    );

    let v = map_reports::validate(&w);
    // (The path nodes' links are among them.)
    assert_eq!(v.total, 17);
    let said: Vec<String> = v
        .problems
        .iter()
        .map(|p| format!("{} {} {}: {}", p.name, p.what, p.code, p.message))
        .collect();
    let want = [
        // What is not there comes first.
        "Trig OnTrigger missing_target: targets 'Gone', which is not in this map",
        "Trig OnTrigger missing_target: targets '<unnamed>', which is not in this map",
        "Door_Main OnOpened unknown_output: fires 'OnOpened', which door entities do not have",
        "Trig OnTrigger unknown_input: calls 'Opne', which door entities do not accept",
        "Trig OnTrigger unknown_input: calls 'Fire', which no member of group 'Bank' accepts",
        "Trig OnTrigger unknown_input: calls 'Boil', which no member of group 'Lights' accepts",
        "Imp OnNothing unknown_output: fires 'OnNothing', which monster entities do not have",
        "Node_2 Node_9 missing_pathnode_target: points to missing PathNode 'Node_9'.",
        "Node_3 Lamp_1 invalid_pathnode_target: points to 'Lamp_1', which is not a PathNode.",
    ];
    assert_eq!(said, want);

    let rows = map_reports::readiness(&w, &root);
    let rows: Vec<(&str, Status)> = rows.iter().map(|r| (r.0.as_str(), r.1)).collect();
    for want in [
        ("decals/blood/splat.png", Status::Missing),
        ("default.png", Status::Tool),
        ("tools/clip.jpg", Status::Tool),
    ] {
        assert!(rows.contains(&want), "{want:?} in {rows:?}");
    }
}

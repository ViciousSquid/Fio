//! The property editor's "Targeted by" on real maps.

use fio_app::props::Targets;
use fio_diff::{load_world, workspace_root};
use fio_world::ObjectRef;

fn thing(w: &fio_world::World, name: &str) -> ObjectRef {
    let r = (0..w.things.len())
        .find(|&r| w.things.props[r].get("name").and_then(|v| v.as_str()) == Some(name))
        .unwrap_or_else(|| panic!("{name}"));
    ObjectRef::Thing(w.things.handle(r))
}

#[test]
fn a_logic_command_is_targeted_by_the_player_start_that_runs_it() {
    let w = load_world(&workspace_root().join("../maps/MonsterTest.json")).unwrap();
    let mut t = Targets::default();
    let got = t.sources(&w, thing(&w, "LogicCommand_1"), 0);
    assert_eq!(
        got,
        [(
            "PlayerStart_1".to_string(),
            "I/O: OnPlayerSpawn".to_string()
        )]
    );
    // Nothing aims at the start itself.
    assert!(t.sources(&w, thing(&w, "PlayerStart_1"), 0).is_empty());
}

#[test]
fn a_monster_page_lists_the_maps_path_nodes() {
    let root = workspace_root().join("..");
    let w = load_world(&root.join("maps/MonsterTest.json")).unwrap();
    let kinds: Vec<&str> = w.things.kind.iter().map(|k| &**k).collect();
    let lists = fio_app::forms::Lists::of(&w, &root, false);
    let names: Vec<&str> = lists.nodes.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(
        names,
        [
            "PathNode_1",
            "PathNode_2",
            "PathNode_3",
            "PathNode_4",
            "PathNode_5"
        ],
        "{kinds:?}"
    );
    assert!(lists.nodes.iter().all(|(_, a)| a == "both"));
}

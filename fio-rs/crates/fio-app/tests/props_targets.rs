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
    let mut w = load_world(&workspace_root().join("../maps/MonsterTest.json")).unwrap();
    let (command, start) = (thing(&w, "LogicCommand_1"), thing(&w, "PlayerStart_1"));
    let mut t = Targets::default();
    let got = t.sources(&mut w, command);
    assert_eq!(
        got,
        [(
            "PlayerStart_1".to_string(),
            "I/O: OnPlayerSpawn".to_string()
        )]
    );
    // Nothing aims at the start itself.
    assert!(t.sources(&mut w, start).is_empty());
}

/// What aims at an object, kept over any edits, is what the index of every
/// object read anew says.
#[test]
fn what_aims_at_an_object_is_as_read_anew() {
    use fio_json::Value;
    use fio_logic::connection::OutputConnection;
    use fio_logic::index::{SceneEntity, TargetIndex};
    use fio_logic::manager::{EntityKind, EntityRef};
    let mut seed = 0x9E3779B97F4A7C15u64;
    let mut below = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as usize % n
    };
    let obj = |text: &str| fio_json::parse(text).unwrap().as_object().unwrap().clone();
    let whole = |w: &fio_world::World| {
        let parse = |l: &[Value]| -> Vec<OutputConnection> {
            l.iter()
                .filter_map(|v| OutputConnection::from_value(v).ok())
                .collect()
        };
        let list = |r: usize| {
            w.brushes.records[r]
                .get("_io_connections")
                .or_else(|| w.brushes.records[r].get("io_connections"))
        };
        let b: Vec<_> = (0..w.brushes.len())
            .map(|r| {
                list(r)
                    .and_then(Value::as_array)
                    .map_or(Vec::new(), |l| parse(l))
            })
            .collect();
        let t: Vec<_> = w.things.io.iter().map(|l| parse(l)).collect();
        let e = |kind, r: usize, props, connections| SceneEntity {
            entity: EntityRef(r as u32),
            kind,
            props,
            connections,
            solid_tool: None,
        };
        let nb = b.len();
        let brushes: Vec<_> = (0..nb)
            .map(|r| e(EntityKind::Brush, r, &w.brushes.records[r], &b[r]))
            .collect();
        let things: Vec<_> = (0..t.len())
            .map(|r| e(EntityKind::Thing, nb + r, &w.things.props[r], &t[r]))
            .collect();
        TargetIndex::build(&brushes, &things)
    };
    let mut w = fio_world::World::new();
    let mut kept = Targets::default();
    let mut seen = 0;
    for step in 0..2500 {
        let (n, id, to) = (below(9), below(12), below(12));
        let wire = format!(
            r#"[{{"output":"O{step}","target_id":"i{to}","target":"n{n}","input":"I"}},{{"output":"P","target":"n{to}","input":"I"}}]"#
        );
        let wire = fio_json::parse(if below(4) == 0 { "[]" } else { &wire }).unwrap();
        let brush = (!w.brushes.is_empty()).then(|| w.brushes.handle(below(w.brushes.len())));
        let thing = (!w.things.is_empty()).then(|| w.things.handle(below(w.things.len())));
        match (below(10), brush, thing) {
            (0, ..) => {
                let _ = w.insert_brush_at(
                    below(20),
                    obj(&format!(
                        r#"{{"id":"i{id}","name":"n{n}","pos":[0,0,0],"size":[8,8,8]}}"#
                    )),
                );
            }
            (1, ..) => {
                let _ = w.insert_thing_record_at(below(20), &obj(&format!(r#"{{"type":"light","pos":[0,0,0],"properties":{{"id":"i{id}","name":"n{n}"}}}}"#)));
            }
            (2, Some(h), _) if below(2) == 0 => {
                let _ = w.remove_brush(h);
            }
            (3, _, Some(h)) if below(2) == 0 => {
                let _ = w.remove_thing(h);
            }
            (4, Some(h), _) => {
                let _ = w.set_brush_field(h, ["io_connections", "_io_connections"][below(2)], wire);
            }
            (5, _, Some(h)) => {
                let _ = w.set_thing_io(h, wire.as_array().unwrap().clone());
            }
            (6, Some(h), _) => {
                let _ = w.set_brush_field(h, "target", Value::Str(format!("n{to}")));
            }
            (7, Some(h), _) => {
                let _ = w.set_brush_field(
                    h,
                    ["is_trigger", "is_mover"][below(2)],
                    Value::Bool(below(2) == 0),
                );
            }
            (8, Some(h), _) => {
                let _ = w.set_brush_field(h, "name", Value::Str(format!("n{n}")));
            }
            (9, _, Some(h)) => {
                let _ = w.set_thing_property(h, "name", Value::Str(format!("n{n}")));
            }
            _ => {}
        }
        let Some(o) = [brush.map(ObjectRef::Brush), thing.map(ObjectRef::Thing)][below(2)] else {
            continue;
        };
        let (props, id) = match o {
            ObjectRef::Brush(h) => match w.brushes.row(h) {
                Some(r) => (&w.brushes.records[r], &w.brushes.ids[r]),
                None => continue,
            },
            ObjectRef::Thing(h) => match w.things.row(h) {
                Some(r) => (&w.things.props[r], &w.things.ids[r]),
                None => continue,
            },
        };
        let name = props.get("name").and_then(Value::as_str).unwrap_or("");
        let nb = w.brushes.len();
        let want = whole(&w).find_targeting_sources(name, id, |e| {
            let r = e.0 as usize;
            let p = if r < nb {
                &w.brushes.records[r]
            } else {
                &w.things.props[r - nb]
            };
            p.get("name")
                .and_then(Value::as_str)
                .unwrap_or("unnamed")
                .to_string()
        });
        seen += want.len();
        assert_eq!(kept.sources(&mut w, o), want, "{step}");
    }
    assert!(seen > 1000, "{seen}");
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

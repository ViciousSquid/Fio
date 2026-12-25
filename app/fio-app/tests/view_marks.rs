//! What the views draw about the map's entities (`fio_app::view_marks`)
//! against the Python oracle (`diff/python/emit_view_icon_fixtures.py`).

use fio_app::view_links::{Kind, Links};
use fio_app::view_marks::icon_path;
use fio_json::Value;
use fio_logic::groups::GroupScene;
use fio_logic::manager::EntityRef;
use fio_logic::OutputConnection;
use fio_world::{ObjectRef, World};

/// Classes Python draws no picture for: a portal, a path node, a light
/// volume and the player's model are drawn as shapes, the others as a dot.
const SHAPES: [&str; 6] = [
    "LightVolume",
    "PathNode",
    "PlayerStart",
    "Portal",
    "Trigger",
    "UnresolvedThing",
];

#[test]
fn every_class_has_pythons_icon() {
    let root = format!("{}/../..", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read(format!("{root}/tests/diff/fixtures/view_marks/icons.json")).unwrap();
    let fixture = fio_json::parse_bytes(&text).unwrap();
    let mut seen = 0;
    for case in fixture.as_array().unwrap() {
        let class = case.get("class").and_then(Value::as_str).unwrap();
        let props = case.get("props").unwrap().as_object().unwrap();
        let files: Vec<&str> = case
            .get("files")
            .unwrap()
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f.as_str().unwrap())
            .collect();
        // (Python's shipped plugins: Deathmatch is no part of Fio 4, the
        // others' classes and files have other names.)
        let class = match class {
            _ if class.starts_with("Deathmatch") => continue,
            "TidyGoal" => "Goal",
            "TidyReceptacle" => "Receptacle",
            "BigWorldSettings" => "BigWorld",
            c => c,
        };
        let now = |f: &str| fio_entities::goals::moved_file(f).unwrap_or_else(|| f.to_string());
        let files: Vec<String> = files.into_iter().map(now).collect();
        let got = icon_path(class, props).map(|f| now(&f));
        if files.is_empty() {
            assert!(SHAPES.contains(&class), "{class}");
            assert_eq!(got, None, "{class}");
        } else {
            let got = got.unwrap_or_else(|| panic!("{class} has no icon"));
            assert!(
                files.contains(&got),
                "{class}: {got}, not {files:?}"
            );
        }
        seen += 1;
    }
    assert!(seen >= 33, "{seen}");
}

/// Whom the runtime's own index would send an input to
/// (`IoManager::execute_input`'s order: id, group id, name, group name).
fn runtime_targets(
    index: &fio_sim::index::EntityIndex,
    world: &World,
    id: &str,
    name: &str,
) -> Vec<ObjectRef> {
    let (brushes, things) = (index.brush_list(world), index.thing_list(world));
    let scene = GroupScene {
        visgroups: &index.visgroups,
        brushes: &brushes,
        things: &things,
    };
    let one = |e: Option<EntityRef>| e.map(|e| vec![e]);
    let found = one(index.find_by_id(world, id))
        .or_else(|| scene.members_by_id(id))
        .or_else(|| one(index.find_by_name(name)))
        .or_else(|| scene.members_by_name(name))
        .unwrap_or_default();
    found.into_iter().filter_map(|e| index.object(e)).collect()
}

/// The I/O links drawn and those the runtime would follow.
fn check_links(world: &mut World) -> usize {
    let mut index = fio_sim::index::EntityIndex::default();
    index.rebuild(world);
    let mut want = std::collections::HashSet::new();
    let mut from = |o: ObjectRef, list: &[Value]| {
        for c in list
            .iter()
            .filter_map(|v| OutputConnection::from_value(v).ok())
        {
            want.extend(
                runtime_targets(&index, world, &c.target_id, &c.target_name)
                    .into_iter()
                    .filter(|t| *t != o)
                    .map(|t| (o, t)),
            );
        }
    };
    for r in 0..world.brushes.len() {
        let list = world.brushes.records[r]
            .get("io_connections")
            .and_then(Value::as_array);
        from(
            ObjectRef::Brush(world.brushes.handle(r)),
            list.map_or(&[][..], |l| l),
        );
    }
    for r in 0..world.things.len() {
        from(
            ObjectRef::Thing(world.things.handle(r)),
            &world.things.io[r],
        );
    }
    let mut links = Links::default();
    links.sync(world, 0);
    let got: std::collections::HashSet<_> = links
        .links
        .iter()
        .filter(|l| matches!(l.kind, Kind::Logic | Kind::Io))
        .map(|l| (l.from, l.to))
        .collect();
    assert_eq!(got.len(), want.len());
    assert!(got == want);
    got.len()
}

#[test]
fn links_lead_where_the_runtime_sends_inputs() {
    // By id, by group id, by name, by group name; two of one name (the last
    // one gets it, a thing before a brush); an unknown id with a good name.
    let c = |id: &str, name: &str| {
        format!(
            r#"{{"output":"OnTrigger","target_id":"{id}","target":"{name}","target_name":"{name}","input":"Toggle"}}"#
        )
    };
    let io = [
        c("L1", "x"),
        c("G1", "x"),
        c("", "twice"),
        c("", "Lamps"),
        c("", "crew"),
        c("gone", "one"),
        c("", "nobody"),
        c("", "me"),
    ]
    .join(",");
    let light = |id: &str, name: &str, more: &str| {
        format!(
            r#"{{"type":"light","pos":[1,2,3],"properties":{{"id":"{id}","name":"{name}"{more}}}}}"#
        )
    };
    let doc = format!(
        r#"{{"version":5,"visgroups":[{{"id":"G1","name":"Lamps","ids":["L2","B2"]}}],
        "brushes":[{{"id":"B1","name":"me","pos":[0,0,0],"size":[8,8,8],"is_trigger":true,"io_connections":[{io}]}},
                   {{"id":"B2","name":"twice","pos":[0,0,0],"size":[8,8,8],"brush_group":"crew"}}],
        "things":[{},{},{},{}]}}"#,
        light("L1", "one", ""),
        light("L2", "twice", ""),
        light("L3", "twice", ""),
        light("L4", "four", r#","brush_group":"crew""#),
    );
    let mut world = fio_app::mapview::load_doc(&fio_json::parse(&doc).unwrap()).unwrap();
    // L1; L2 and B2; L3; (Lamps: the same two); B2 and L4.
    assert_eq!(check_links(&mut world), 5);
}

#[test]
fn every_maps_links_are_the_runtimes_and_an_idle_frame_derives_nothing() {
    let root = format!("{}/../..", env!("CARGO_MANIFEST_DIR"));
    let mut links = 0;
    for map in [
        "_SHOWCASE",
        "Elevator_Test",
        "Email_Terminals_Test",
        "Office_1970s",
        "Office_Floor",
        "splitflap_test",
        "conference_room",
    ] {
        let mut world = fio_app::mapview::load_world(&format!("{root}/maps/{map}.json")).unwrap();
        links += check_links(&mut world);
        let mut held = Links::default();
        assert!(held.sync(&mut world, 0));
        assert!(!held.sync(&mut world, 0), "{map}: nothing changed");
    }
    assert!(links > 1_000, "{links}");
}

/// Links kept over any edits are those of a whole reading; a name no link was
/// looked for by does not have them matched up again.
#[test]
fn links_kept_are_those_read_anew() {
    let mut seed = 0x9E3779B97F4A7C15u64;
    let mut below = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as usize % n
    };
    let obj = |text: &str| fio_json::parse(text).unwrap().as_object().unwrap().clone();
    let kinds = [
        "light",
        "pathnode",
        "portal",
        "monster",
        "logicgate",
    ];
    let mut w = World::new();
    let mut kept = Links::default();
    let (mut groups, mut seen, mut spared) = (0, 0, 0);
    for step in 0..4000 {
        // (Names, ids and groups out of one small hat, so that they meet.)
        let word = |n: usize| {
            Value::Str(if n > 7 {
                String::new()
            } else {
                format!("n{n}")
            })
        };
        let (a, b) = (word(below(9)), word(below(9)));
        let text = |v: &Value| v.as_str().unwrap().to_string();
        let wire = format!(
            r#"[{{"output":"O","target_id":"{}","target":"{}","input":"I"}}]"#,
            text(&a),
            text(&b)
        );
        let wire = fio_json::parse(&wire).unwrap();
        let brush = (!w.brushes.is_empty()).then(|| w.brushes.handle(below(w.brushes.len())));
        let thing = (!w.things.is_empty()).then(|| w.things.handle(below(w.things.len())));
        let id = below(12);
        match (below(14), brush, thing) {
            (0, ..) => {
                let rec = obj(&format!(
                    r#"{{"id":"n{id}","pos":[0,0,0],"size":[8,8,8],"is_trigger":true}}"#
                ));
                w.insert_brush_at(below(20), rec);
            }
            (1 | 2, ..) => {
                let kind = kinds[below(kinds.len())];
                let rec = obj(&format!(
                    r#"{{"type":"{kind}","pos":[0,0,0],"properties":{{"id":"n{id}","patrol":true}}}}"#
                ));
                w.insert_thing_record_at(below(20), &rec);
            }
            (3, Some(h), _) if below(2) == 0 => {
                let _ = w.remove_brush(h);
            }
            (4, _, Some(h)) if below(2) == 0 => {
                let _ = w.remove_thing(h);
            }
            (5, Some(h), _) => {
                let _ = w.set_brush_field(h, ["name", "brush_group"][below(2)], a);
            }
            (6, _, Some(h)) => {
                let _ = w.set_thing_property(h, ["name", "brush_group"][below(2)], a);
            }
            (7, Some(h), _) => {
                let _ = w.set_brush_field(h, "io_connections", wire);
            }
            (8, _, Some(h)) => {
                let _ = w.set_thing_io(h, wire.as_array().unwrap().clone());
            }
            (9 | 10, _, Some(h)) => {
                let key = [
                    "next_node",
                    "portal_target",
                    "patrol_target",
                    "path_target",
                ][below(4)];
                w.set_thing_property(h, key, a);
            }
            (11, ..) if below(4) == 0 => {
                let g = format!(
                    r#"[{{"id":"n{id}","name":"{}","ids":["n1","n9"]}}]"#,
                    text(&b)
                );
                w.set_level_value("visgroups", Some(fio_json::parse(&g).unwrap()));
                groups += 1;
            }
            (12, _, Some(h)) => {
                kept.sync(&mut w, groups);
                let before = kept.resolved;
                w.set_thing_property(h, "name", Value::Str(format!("nobody {step}")));
                w.set_thing_property(h, "radius", Value::Int(step));
                kept.sync(&mut w, groups);
                spared += usize::from(kept.resolved == before);
            }
            _ => {}
        }
        kept.sync(&mut w, groups);
        let mut fresh = Links::default();
        fresh.sync(&mut w, groups);
        assert_eq!(kept.links, fresh.links, "{step}");
        assert!(kept.portals().eq(fresh.portals()));
        seen += fresh.links.len();
    }
    assert!(seen > 10_000 && spared > 20, "{seen} {spared}");
}

/// `cargo test --release -p fio-app --test view_marks -- --ignored --nocapture`
#[test]
#[ignore = "a measurement"]
fn time_the_big_map() {
    let root = format!("{}/../..", env!("CARGO_MANIFEST_DIR"));
    let mut world =
        fio_app::mapview::load_world(&format!("{root}/maps/Office_1970s.json")).unwrap();
    let mut scene = fio_app::scene::Scene::new();
    let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1e3;
    let mut pass = |world: &mut World, what: &str| {
        scene.sync(world, &[]);
        scene.sync_entities_picked(world, None, [0.0; 3], None);
        let t = std::time::Instant::now();
        scene.sync_marks(world, &[], 0);
        println!("{what}: {:.3} ms, {} links", ms(t), scene.marks.drawn.len());
    };
    pass(&mut world, "first");
    pass(&mut world, "idle");
    let h = world.things.handle(100);
    let p = world.things.pos[100];
    world.set_thing_pos(h, p + fio_math::DVec3::new(16.0, 0.0, 0.0));
    pass(&mut world, "one entity moved");
    let of_brush = world.brushes.handle(100);
    world
        .brush_record_mut(of_brush)
        .unwrap()
        .insert("name", Value::Str("renamed".into()));
    pass(&mut world, "one brush renamed");
}

/// Play's `pick`: every object's wires, their words too, as Python has them
/// (`diff/python/emit_pick_wire_fixtures.py`).
#[test]
fn a_picked_objects_wires_are_pythons() {
    let root = format!("{}/../..", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read(format!("{root}/tests/diff/fixtures/pick_wires.json")).unwrap();
    let fixture = fio_json::parse_bytes(&text).unwrap();
    let mut seen = 0;
    for (map, want) in fixture.as_object().unwrap().iter() {
        let w = fio_app::mapview::load_world(&format!("{root}/maps/{map}.json")).unwrap();
        let id = |o: ObjectRef| match o {
            ObjectRef::Brush(h) => w.brushes.ids[w.brushes.row(h).unwrap()].to_string(),
            ObjectRef::Thing(h) => w.things.ids[w.things.row(h).unwrap()].to_string(),
        };
        let brushes = (0..w.brushes.len()).map(|r| ObjectRef::Brush(w.brushes.handle(r)));
        let things = (0..w.things.len()).map(|r| ObjectRef::Thing(w.things.handle(r)));
        // Of a big map some objects, those with wires among them.
        let step = (w.brushes.len() + w.things.len()) / 60 + 1;
        let wired = want
            .as_object()
            .unwrap()
            .iter()
            .step_by(step / 8 + 1)
            .filter_map(|(id, _)| w.lookup_id(id));
        for o in brushes.chain(things).step_by(step).chain(wired) {
            let wires = fio_app::view_links::wires_of(&w, o);
            let mut got: Vec<[String; 3]> = wires
                .into_iter()
                .map(|l| [id(l.from), id(l.to), l.text])
                .collect();
            got.sort();
            let list = want
                .get(&id(o))
                .and_then(Value::as_array)
                .map_or(&[][..], |l| l);
            let want: Vec<[String; 3]> = list
                .iter()
                .map(|l| std::array::from_fn(|i| l.as_array().unwrap()[i].as_str().unwrap().into()))
                .collect();
            assert_eq!(got, want, "{map} {}", id(o));
            seen += got.len();
        }
    }
    assert!(seen > 300, "{seen}");
}

#[test]
fn the_inspect_window_shows_pythons_rows() {
    let root = format!("{}/../..", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(format!("{root}/tests/diff/fixtures/inspect.json")).unwrap();
    // (Where that picture lies now.)
    let text = text.replace("plugins/bigworld/assets/", "assets/sprites/");
    let fixture = fio_json::parse(&text).unwrap();
    let mut seen = 0;
    for (map, want) in fixture.as_object().unwrap().iter() {
        let file = fio_diff::map_file(format!("{root}/maps/{map}.json").as_ref());
        let w = fio_app::mapview::load_world(file.to_str().unwrap()).unwrap();
        for (id, want) in want.as_object().unwrap().iter() {
            let Some(ObjectRef::Thing(h)) = w.lookup_id(id) else {
                panic!("{map} {id}")
            };
            let d = fio_app::inspect::Inspected::new(&w, h).unwrap();
            let text = |s: &str| Value::Str(s.into());
            let sections = d.sections.iter().map(|(heading, rows)| {
                let rows = rows
                    .iter()
                    .map(|(a, b)| Value::Array(vec![text(a), text(b)]))
                    .collect();
                Value::Array(vec![text(heading), Value::Array(rows)])
            });
            // Python's name of the class here called `bigworld`.
            let kind = if d.subtitle == "bigworld" {
                "bigworldsettings"
            } else {
                &d.subtitle
            };
            let got = Value::Array(vec![
                text(&d.title),
                text(kind),
                Value::Array(sections.collect()),
            ]);
            assert_eq!(&got, want, "{map} {id}");
            seen += 1;
        }
    }
    assert!(seen > 40, "{seen}");
}

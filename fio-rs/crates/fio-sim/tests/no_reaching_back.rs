//! No reaching back (ARCHITECTURE): with nothing changing, what a stage of
//! the tick looks at does not grow with the map. Counted, not timed
//! (`fio_prof::tally`), over the same second of Play on a map and on one with
//! twice as much in it, all of what is added far from the player.
//!
//! `cargo test -p fio-sim --test no_reaching_back -- --nocapture` prints what
//! each stage looked at. A release build counts nothing: these tests do
//! nothing there.

use fio_json::{Map, Value};
use fio_prof::tally::{self, Looked};
use fio_sim::PlaySession;
use fio_world::World;

/// Stages that still look at more on a larger map with nothing changing, and
/// what is left to do in each. One that is mended must be taken out: a stage
/// listed here that no longer grows fails the test.
const NOT_YET: &[(&str, &str)] = &[
    (
        "movers, doors, groups",
        "every door's code against the last, every group's leader",
    ),
    (
        "carried lights, paths, rotations",
        "every parented light, path light and Rotate at rest",
    ),
    (
        "io, gravity volumes, timers, fades",
        "every logic timer's record; every gravity volume",
    ),
    ("texture lights", "every light that follows a picture"),
    (
        "gui aim, use key",
        "every door's reach; every GUI carrier (gui_runtime.rs)",
    ),
    ("pickups", "every Prop's handle (pickups.rs)"),
    ("monsters: left behind", "every monster that drops things"),
    ("physics", "every body's thing (props.rs)"),
    ("triggers", "every trigger's record (triggers.rs)"),
    ("portals", "every portal (portals.rs)"),
    ("monster ai", "every monster's handle, flags and revision"),
];

fn world(brushes: &[String], things: &[String]) -> World {
    let doc = format!(
        r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#,
        brushes.join(","),
        things.join(",")
    );
    World::from_level(&fio_json::parse(&doc).unwrap()).unwrap()
}

fn thing(kind: &str, id: &str, at: [i32; 3], more: &str) -> String {
    let [x, y, z] = at;
    format!(
        r#"{{"type":"{kind}","pos":[{x},{y},{z}],"properties":{{"id":"{id}","name":"{id}"{more}}}}}"#
    )
}

fn brush(id: &str, at: [i32; 3], size: [i32; 3], more: &str) -> String {
    format!(r#"{{"id":"{id}","name":"{id}","pos":{at:?},"size":{size:?}{more}}}"#)
}

/// Resting: a crate on the floor. One in ten can be collected.
fn prop(i: usize, at: [i32; 3]) -> String {
    let more = if i % 10 == 0 {
        r#","collect_enabled":true,"collect_type":"health""#
    } else {
        ""
    };
    let more = format!(
        r#","physics_enabled":true,"gravity":true,"render_mode":"billboard","sprite_size":[32,32],"collision_size":[32,32,32]{more}"#
    );
    thing("prop_physics", &format!("prop{i}"), at, &more)
}

/// Asleep, and of the player's own team: nothing there to wake it.
fn monster(i: usize, at: [i32; 3]) -> String {
    let more = match i % 10 {
        0 => r#","takes_health":true,"health":50"#,
        1 => r#","inventory_enabled":true,"drops_items":true,"inventory":{"gun1":1}"#,
        _ => "",
    };
    let more = format!(
        r#","triggered":true,"sprite_width":128,"sprite_height":192,"sprite_direction":8{more}"#
    );
    thing("monster", &format!("monster{i}"), at, &more)
}

/// One of each of what moves, tells, or can be used, all at rest.
fn gadgets(i: usize, at: [i32; 2], brushes: &mut Vec<String>, things: &mut Vec<String>) {
    let [x, z] = at;
    let id = |what: &str| format!("{what}{i}");
    let near = |dx: i32, y: i32, dz: i32| [x + dx, y, z + dz];
    let lift = id("lift");
    let group = format!(r#","brush_group":"group{i}""#);
    let of_lift = format!(r#","parent_mover":"{lift}""#);
    let mut b = |what: &str, at: [i32; 3], size: [i32; 3], more: &str| {
        brushes.push(brush(&id(what), at, size, more));
    };
    b("door", near(0, 88, 0), [128, 176, 8], r#","is_door":true"#);
    let mover = format!(r#","is_mover":true,"speed":60,"distance":120{group}"#);
    b("lift", near(300, 40, 0), [64, 16, 64], &mover);
    b("rail", near(300, 80, 0), [64, 8, 8], &group);
    b(
        "trigger",
        near(0, 64, 300),
        [64, 128, 64],
        r#","is_trigger":true,"trigger_type":"Multiple","trigger_poll_interval":0.25"#,
    );
    b(
        "pull",
        near(300, 200, 300),
        [64, 64, 64],
        r#","is_gravity_volume":true,"gravity_direction":"up","gravity_strength":1.0,"gravity_enabled":true"#,
    );
    let screen = r#","gui_faces":{"north":{"size":[64,64],"enabled":true,"elements":[{"type":"text","name":"t","rect":[0,0,64,32],"text":"READY"}]}}"#;
    b("screen", near(-300, 64, 0), [64, 64, 8], screen);
    let mut t = |kind: &str, what: &str, at: [i32; 3], more: &str| {
        things.push(thing(kind, &id(what), at, more));
    };
    let node = format!(r#","path_target":"node{i}","path_start_on":false"#);
    let pair = |to: &str| {
        format!(
            r#","portal_target":"{}","width":64,"height":96,"active":true"#,
            id(to)
        )
    };
    let turns = r#","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","no_collision":false,"collision_shape":"aabb","rotate_enabled":true,"rotate_axis":"y","rotate_autostart":false"#;
    t("light", "lamp", near(300, 100, 20), &of_lift);
    t("decal", "sign", near(300, 48, 0), &of_lift);
    t("light", "roamer", near(0, 200, 0), &node);
    t("path_node", "node", near(100, 200, 0), "");
    t(
        "light",
        "picture",
        near(0, 220, 0),
        r#","colour_from_texture":"office_carpet.png""#,
    );
    t("prop", "fan", near(-300, 0, 300), turns);
    let idle = r#","interval":0.1,"start_on":false,"timer_enabled":false"#;
    t("logic_timer", "timer", near(0, 0, 0), idle);
    t(
        "levelchanger",
        "exit",
        near(0, 40, 600),
        r#","target_map":"none","usable":true"#,
    );
    t(
        "effect",
        "fire",
        near(-300, 0, 600),
        r#","effect_type":"FIRE""#,
    );
    t("speaker", "speaker", near(0, 0, 40), "");
    t(
        "prop_physics",
        "barrel",
        near(300, 16, 600),
        r#","physics_enabled":true,"explosive":true,"collision_size":[32,32,32]"#,
    );
    t("portal", "in", near(600, 96, 0), &pair("out"));
    t("portal", "out", near(600, 96, 600), &pair("in"));
}

/// The player in the middle of a few of each, and `far` thousand props, with
/// all else in proportion, where the streaming has parked them.
fn big_world(far: usize) -> World {
    let mut brushes = vec![brush("floor", [0, -8, 0], [65536, 16, 65536], "")];
    let mut things = vec![
        thing("playerstart", "start", [0, 48, 0], r#","primary":true"#),
        thing(
            "bigworldsettings",
            "bw",
            [0, 32, 0],
            r#","enabled":true,"disk_streaming":false,"activation_radius":2048.0,"deactivation_radius":3072.0,"sim_near_radius":1024.0"#,
        ),
    ];
    for i in 0..20 {
        things.push(prop(
            i,
            [400 + 60 * (i as i32 % 5), 16, 60 * (i as i32 / 5)],
        ));
    }
    for i in 0..5 {
        things.push(monster(i, [-900, 96, 150 * i as i32]));
    }
    gadgets(0, [0, -900], &mut brushes, &mut things);
    // (Rows a cell deep, from well past the radii on.)
    let place =
        |i: usize, apart: i32, from: i32| [from + apart * (i as i32 % 80), apart * (i as i32 / 80)];
    for i in 20..far * 1000 {
        let [x, z] = place(i, 80, 8000);
        things.push(prop(i, [x, 16, z]));
    }
    for i in 5..far * 160 {
        let [x, z] = place(i, 160, -24000);
        things.push(monster(i, [x, 96, z]));
    }
    for i in 1..far * 4 {
        let at = [
            -24000 + 1400 * (i as i32 % 30),
            -9000 - 1400 * (i as i32 / 30),
        ];
        gadgets(i, at, &mut brushes, &mut things);
    }
    world(&brushes, &things)
}

/// Office_1970s: `copies` more of all that is in it but the start and the
/// Big World's settings, each past the last. (The copies' wires go to the
/// first.)
fn office(copies: usize) -> World {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../maps/Office_1970s.json");
    let doc = fio_json::parse_bytes(&fio_format::pack_maps::read(&path).unwrap()).unwrap();
    let doc = doc.as_object().unwrap();
    let renamed = |m: &mut Map, k: usize| {
        for key in ["id", "name", "brush_group"] {
            if let Some(Value::Str(s)) = m.get_mut(key) {
                s.push_str(&format!("+{k}"));
            }
        }
    };
    let moved = |m: &mut Map, k: usize| {
        if let Some(mut p) = m.get("pos").and_then(Value::as_vec3) {
            p[0] += 30000.0 * k as f64;
            m.insert("pos", Value::vec3(p));
        }
    };
    let mut out = doc.clone();
    for list in ["brushes", "things"] {
        let first = doc.get(list).and_then(Value::as_array).unwrap();
        let mut all = first.clone();
        for k in 1..=copies {
            for rec in first {
                let kind = rec.get("type").and_then(Value::as_str);
                if matches!(kind, Some("playerstart" | "bigworldsettings")) {
                    continue;
                }
                let mut rec = rec.as_object().unwrap().clone();
                moved(&mut rec, k);
                match rec.get_mut("properties") {
                    Some(Value::Object(p)) => {
                        // Nothing starts that does not stand still.
                        p.insert("start_on", Value::Bool(false));
                        p.insert("timer_enabled", Value::Bool(false));
                        renamed(p, k)
                    }
                    _ => renamed(&mut rec, k),
                }
                all.push(Value::Object(rec));
            }
        }
        out.insert(list, Value::Array(all));
    }
    World::from_level(&Value::Object(out)).unwrap()
}

/// What each stage looks at in a second of a player standing still, once all
/// has come to rest.
fn looked_at(mut w: World) -> Vec<(&'static str, Looked)> {
    fio_par::with_threads(1, || {
        let mut s = PlaySession::start(&mut w).unwrap();
        for _ in 0..600 {
            s.tick_on(&mut w);
        }
        tally::begin();
        for _ in 0..60 {
            s.tick_on(&mut w);
        }
        let seen = tally::take();
        s.stop(&mut w);
        seen
    })
}

/// The stages that look at more in `large` than in `small`, and by how much.
fn growing(
    name: &str,
    [small, large]: [Vec<(&'static str, Looked)>; 2],
) -> Vec<(&'static str, String)> {
    println!("{name}: rows / records / lookups in 60 ticks, on the map and with twice as much");
    let show = |l: &Looked| format!("{}/{}/{}", l.rows, l.records, l.lookups);
    let mut out = Vec::new();
    for (stage, more) in &large {
        let found = small.iter().find(|s| s.0 == *stage);
        let few = found.map_or(Looked::default(), |s| s.1);
        println!("  {stage:<36} {:>22} {:>22}", show(&few), show(more));
        let grows = [
            (few.rows, more.rows),
            (few.records, more.records),
            (few.lookups, more.lookups),
        ];
        if grows.iter().any(|(few, more)| more > few) {
            let line = format!("{name}: {stage}: {} -> {}", show(&few), show(more));
            out.push((*stage, line));
        }
    }
    out
}

#[test]
fn at_rest_no_stage_looks_at_more_on_a_larger_map() {
    if !cfg!(debug_assertions) {
        return;
    }
    // (Each on a thread, and with a worker, of its own.)
    let [big, bigger, office_, offices] = std::thread::scope(|s| {
        [
            s.spawn(|| looked_at(big_world(5))),
            s.spawn(|| looked_at(big_world(10))),
            s.spawn(|| looked_at(office(0))),
            s.spawn(|| looked_at(office(1))),
        ]
        .map(|t| t.join().unwrap())
    });
    let mut found = growing("Big World", [big, bigger]);
    found.extend(growing("Office_1970s", [office_, offices]));
    let listed = |stage: &str| NOT_YET.iter().any(|n| n.0 == stage);
    let new: Vec<&str> = found
        .iter()
        .filter(|f| !listed(f.0))
        .map(|f| &*f.1)
        .collect();
    assert!(new.is_empty(), "these reach back:\n{}", new.join("\n"));
    for (stage, _) in NOT_YET {
        assert!(
            found.iter().any(|f| f.0 == *stage),
            "{stage} is mended: take it out of NOT_YET"
        );
    }
}

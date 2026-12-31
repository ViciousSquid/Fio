//! Large maps to count and time a tick on.
// (Each test takes some of them.)
#![allow(dead_code)]

use fio_json::{Map, Value};
use fio_world::World;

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
        r#"{{"type":"{kind}","pos":[{x},{y},{z}],"properties":{{"type":"{kind}","id":"{id}","name":"{id}"{more}}}}}"#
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
pub fn big_world(far: usize) -> World {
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

/// A floor and `n` lifts 400 apart, the start in their middle.
pub fn lifts(n: usize) -> World {
    let mut brushes = vec![brush("floor", [0, -8, 0], [65536, 16, 65536], "")];
    let wide = (n as f64).sqrt().ceil() as i32;
    for i in 0..n as i32 {
        let at = |k: i32| 400 * (k - wide / 2) + 200;
        let more = r#","is_mover":true,"speed":60,"distance":120"#;
        let lift = [at(i % wide), 40, at(i / wide)];
        brushes.push(brush(&format!("lift{i}"), lift, [64, 16, 64], more));
    }
    let start = thing("playerstart", "start", [0, 48, 0], r#","primary":true"#);
    world(&brushes, &[start])
}

/// Office_1970s: `copies` more of all that is in it but the start and the
/// Big World's settings, each past the last. (The copies' wires go to the
/// first.)
pub fn office(copies: usize) -> World {
    with_copies("Office_1970s", copies)
}

/// The map of that name, and `copies` more of it 30,000 apart, at rest.
pub fn with_copies(map: &str, copies: usize) -> World {
    let maps = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../maps");
    let path = maps.join(format!("{map}.json"));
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
                        p.insert("rotate_autostart", Value::Bool(false));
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

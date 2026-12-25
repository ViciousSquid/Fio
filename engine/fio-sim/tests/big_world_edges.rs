//! Big World where something is not where the map put it: a train that
//! leaves its cells, a thing moved while it was far away, a player or a
//! camera that is suddenly somewhere else.

use fio_json::Value;
use fio_sim::session::{Held, PlaySession};
use fio_sim::TICK_DT;
use fio_world::{ObjectRef, World};
use std::path::{Path, PathBuf};

const FAR: f64 = 20_000.0;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn brush(id: &str, [x, y, z]: [f64; 3], [w, h, d]: [f64; 3], more: &str) -> String {
    format!(r#"{{"id":"{id}","name":"{id}","pos":[{x},{y},{z}],"size":[{w},{h},{d}]{more}}}"#)
}

fn thing(kind: &str, id: &str, [x, y, z]: [f64; 3], more: &str) -> String {
    format!(
        r#"{{"type":"{kind}","pos":[{x},{y},{z}],"properties":{{"type":"{kind}","id":"{id}","name":"{id}"{more}}}}}"#
    )
}

const RADII: &str = r#","activation_radius":1000,"deactivation_radius":1400"#;

/// A world with the switch, a floor and a player at the origin.
fn world(brushes: &[String], things: &[String]) -> World {
    let mut b = vec![brush("floor", [0.0, -8.0, 0.0], [512.0, 16.0, 512.0], "")];
    let mut t = vec![
        thing(
            "playerstart",
            "Start",
            [0.0, 48.0, 0.0],
            r#","primary":true"#,
        ),
        thing("BigWorld", "Big", [0.0; 3], RADII),
    ];
    b.extend_from_slice(brushes);
    t.extend_from_slice(things);
    let doc = format!(
        r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#,
        b.join(","),
        t.join(",")
    );
    World::from_level(&fio_json::parse(&doc).unwrap()).unwrap()
}

fn play(brushes: &[String], things: &[String]) -> (World, PlaySession) {
    let mut w = world(brushes, things);
    let s = PlaySession::start_in(&mut w, &root()).unwrap();
    assert!(s.streaming.is_some());
    (w, s)
}

fn run(s: &mut PlaySession, w: &mut World, ticks: usize) {
    for _ in 0..ticks {
        s.tick_on(w);
    }
}

fn put(s: &mut PlaySession, to: [f64; 3]) {
    s.players.body.pos = to.map(|v| v as f32).into();
    s.players.body.velocity = Default::default();
}

/// Whether the object with this id is live.
fn live(w: &World, id: &str) -> bool {
    match w.lookup_id(id).unwrap() {
        ObjectRef::Brush(h) => !w.brushes.is_parked(w.brushes.row(h).unwrap()),
        ObjectRef::Thing(h) => !w.things.is_parked(w.things.row(h).unwrap()),
    }
}

fn handle(w: &World, id: &str) -> fio_world::Handle {
    match w.lookup_id(id).unwrap() {
        ObjectRef::Brush(h) | ObjectRef::Thing(h) => h,
    }
}

fn train(id: &str, at: [f64; 3], east: f64, more: &str) -> String {
    let more = format!(
        r#","is_mover":true,"start_on":true,"speed":3000,"distance":{},"direction":[{},0,0]{more}"#,
        east.abs(),
        east.signum()
    );
    brush(id, at, [256.0, 16.0, 256.0], &more)
}

#[test]
fn a_train_is_there_for_who_rides_it_however_far_it_goes() {
    let (mut w, mut s) = play(&[train("train", [0.0, 0.0, 0.0], FAR, "")], &[]);
    run(&mut s, &mut w, 30);
    for _ in 0..340 {
        run(&mut s, &mut w, 1);
        let at = s.players.body.pos;
        assert!(live(&w, "train") && at.y > 0.0, "at {at:?}");
    }
    assert!(s.players.body.pos.x > 4000.0, "{:?}", s.players.body.pos);
    assert!(!live(&w, "floor"));
}

/// With a lamp, a sign and a portal on it, and the rest of its group.
#[test]
fn a_train_that_comes_from_far_away_is_there_with_all_it_carries() {
    let near = |z: f64| [FAR + z, 40.0, 300.0];
    let brushes = [
        train("train", [FAR, 0.0, 300.0], -FAR, r#","brush_group":"g""#),
        brush(
            "wagon",
            [FAR + 300.0, 0.0, 300.0],
            [64.0; 3],
            r#","brush_group":"g""#,
        ),
    ];
    let on = r#","parent_mover":"train""#;
    let things = [
        thing("light", "lamp", near(0.0), &format!(r#","radius":100{on}"#)),
        thing("decal", "sign", near(10.0), on),
        thing(
            "portal",
            "door",
            near(20.0),
            &format!(r#","active":true{on}"#),
        ),
        thing("prop", "crate", near(30.0), r#","brush_group":"g""#),
    ];
    let (mut w, mut s) = play(&brushes, &things);
    let all = ["train", "wagon", "lamp", "sign", "door", "crate"];
    run(&mut s, &mut w, 2);
    assert!(all.iter().all(|id| !live(&w, id)));
    // There and back again (it turns at once), nobody moving.
    let mut came = false;
    for _ in 0..1000 {
        run(&mut s, &mut w, 1);
        let x = s
            .gameplay
            .state
            .movers
            .position_of(handle(&w, "train"))
            .unwrap()[0];
        if x.abs() < 400.0 {
            came = true;
            let there = all.map(|id| live(&w, id));
            assert_eq!(there, [true; 6], "at {x}");
        } else if x > 2400.0 {
            assert!(!live(&w, "train") && !live(&w, "wagon"), "at {x}");
        }
    }
    assert!(came);
}

/// What moves inside its own cells is parked with them as ever.
#[test]
fn a_mover_that_stays_in_its_cell_changes_nothing() {
    let (mut w, mut s) = play(&[train("lift", [100.0, 0.0, 256.0], 100.0, "")], &[]);
    run(&mut s, &mut w, 100);
    assert!(live(&w, "lift"));
    put(&mut s, [FAR, 48.0, 0.0]);
    run(&mut s, &mut w, 2);
    assert!(!live(&w, "lift"));
}

fn load(s: &mut PlaySession, w: &mut World, saved: &fio_json::Map) {
    let plan = fio_format::savegame::plan(saved.clone(), None, "m", false).unwrap();
    s.restore_save(w, plan);
}

#[test]
fn a_thing_that_had_walked_to_the_player_is_beside_them_after_a_load() {
    let things = [
        thing("monster", "wolf", [FAR, 0.0, 0.0], ""),
        thing("light", "torch", [FAR, 0.0, 0.0], r#","radius":100"#),
    ];
    let (mut w, mut s) = play(&[], &things);
    run(&mut s, &mut w, 2);
    let mut saved = s.capture_save(&w, "m", "now");
    let text = fio_json::dumps_compact(&Value::Object(saved.clone()));
    // (As if they had: the place is all that differs.)
    let there = text.replace("[20000,0,0]", "[200.0,0.0,0.0]");
    let there = there.replace("[20000.0,0.0,0.0]", "[200.0,0.0,0.0]");
    assert_ne!(there, text);
    saved = match fio_json::parse(&there).unwrap() {
        Value::Object(m) => m,
        _ => unreachable!(),
    };
    load(&mut s, &mut w, &saved);
    assert_eq!(
        w.things.pos[w.things.row(handle(&w, "wolf")).unwrap()].x,
        200.0
    );
    assert!(live(&w, "wolf") && live(&w, "torch"));
}

#[test]
fn a_parked_thing_put_beside_the_player_comes_in() {
    let things = [
        thing("monster", "wolf", [FAR, 0.0, 0.0], ""),
        thing("light", "torch", [FAR, 0.0, 0.0], r#","radius":100"#),
        thing("prop", "crate", [FAR, 0.0, 0.0], ""),
    ];
    let (mut w, mut s) = play(&[], &things);
    run(&mut s, &mut w, 2);
    for id in ["wolf", "torch", "crate"] {
        assert!(!live(&w, id));
        let h = handle(&w, id);
        s.place_thing(&mut w, h, [200.0, 0.0, 200.0]);
        run(&mut s, &mut w, 1);
        assert!(live(&w, id), "{id}");
        // And as Python: resident, it is parked when the player crosses.
        s.place_thing(&mut w, h, [FAR, 0.0, 200.0]);
        run(&mut s, &mut w, 1);
        put(&mut s, [-300.0, 48.0, 0.0]);
        run(&mut s, &mut w, 2);
        assert!(!live(&w, id), "{id}");
        put(&mut s, [0.0, 48.0, 0.0]);
        run(&mut s, &mut w, 2);
    }
}

fn portal(id: &str, x: f64, to: &str, yaw: i32) -> String {
    let more = format!(
        r#","portal_target":"{to}","width":200,"height":256,"rotation":[{yaw},0,0],"active":true,"portal_direction":"both""#
    );
    thing("portal", id, [x, 128.0, -100.0], &more)
}

#[test]
fn the_other_side_of_a_portal_is_there_as_the_player_arrives() {
    let floor = brush("there", [FAR, -8.0, -100.0], [1000.0, 16.0, 1000.0], "");
    let (mut w, mut s) = play(
        &[floor],
        &[portal("In", 0.0, "Out", 0), portal("Out", FAR, "In", 0)],
    );
    run(&mut s, &mut w, 20);
    s.players.body.angle = (-90.0f64).to_radians();
    let mut arrived = false;
    for _ in 0..120 {
        s.players.body.velocity.z = -300.0;
        run(&mut s, &mut w, 1);
        if s.players.body.pos.x > 10_000.0 {
            assert!(live(&w, "there"), "on the tick of the transit");
            arrived = true;
            break;
        }
    }
    assert!(arrived, "{:?}", s.players.body.pos);
}

/// What an open portal shows is live before anyone is through it, the way
/// back is once they are, and what is behind a closed or a far one is not.
#[test]
fn what_a_portal_shows_is_live_before_the_player_is_through() {
    let floor = brush("there", [FAR, -8.0, -100.0], [1000.0, 16.0, 1000.0], "");
    let (mut w, mut s) = play(
        &[floor],
        &[portal("In", 0.0, "Out", 0), portal("Out", FAR, "In", 0)],
    );
    run(&mut s, &mut w, 20);
    assert!(live(&w, "there") && live(&w, "floor"), "seen through it");
    s.fire_input(&mut w, "In", "Disable", "");
    run(&mut s, &mut w, 3);
    put(&mut s, [-300.0, 48.0, 0.0]);
    run(&mut s, &mut w, 3);
    assert!(!live(&w, "there"), "closed");
    s.fire_input(&mut w, "In", "Enable", "");
    run(&mut s, &mut w, 3);
    assert!(live(&w, "there"), "open again");
    // As far away as it is to the portal and on from its partner.
    put(&mut s, [-6000.0, 48.0, 0.0]);
    run(&mut s, &mut w, 3);
    assert!(!live(&w, "there"), "far from it");
    put(&mut s, [FAR, 48.0, 0.0]);
    run(&mut s, &mut w, 3);
    assert!(live(&w, "there") && live(&w, "floor"), "the way back");
}

/// Through a pair of portals the drawn eye goes on at the pace it had: from
/// tick to tick and between them, before the pair until it is through.
#[test]
fn the_drawn_eye_goes_through_a_portal_without_a_jump() {
    // (In faces the player, who walks to -z; Out leads on to +x.)
    let there = brush("there", [FAR, -8.0, 0.0], [1000.0, 16.0, 1000.0], "");
    let gates = |on: bool| {
        let to = |n: &str| if on { n.to_string() } else { String::new() };
        [
            portal("In", 0.0, &to("Out"), 0),
            portal("Out", FAR, &to("In"), 90),
        ]
    };
    let mut path: [Vec<[f64; 4]>; 2] = Default::default();
    for (on, path) in [false, true].into_iter().zip(&mut path) {
        let (mut w, mut s) = play(std::slice::from_ref(&there), &gates(on));
        run(&mut s, &mut w, 20);
        s.players.body.angle = (170.0f64).to_radians();
        let held = Held {
            forward: true,
            ..Held::default()
        };
        // (Not as far as the floor's edge.)
        for _ in 0..340 {
            s.advance(&mut w, TICK_DT / 4.0, held);
            let e = s.render_eye();
            path.push([e.pos[0], e.pos[1], e.pos[2], e.angle]);
        }
        assert_eq!(on, s.players.body.pos.x > 10_000.0);
    }
    // Where the plain walk is, by the pair: the eye at (x, y, z) before In is
    // at (z', y, x') behind Out.
    let mut through = 0;
    for (plain, seen) in path[0].iter().zip(&path[1]) {
        let far = seen[0] > 10_000.0;
        through += usize::from(far);
        assert_eq!(far, plain[2] < -100.0, "{plain:?} {seen:?}");
        let want = if far { behind(*plain) } else { *plain };
        for k in 0..4 {
            let mut d = (want[k] - seen[k]).abs();
            if k == 3 {
                d = d.rem_euclid(std::f64::consts::TAU);
                d = d.min(std::f64::consts::TAU - d);
            }
            assert!(d < 0.1, "{want:?} {seen:?}");
        }
    }
    assert!(through > 20);
}

/// A place and a heading before In as they are behind Out: a quarter turn.
fn behind([x, y, z, angle]: [f64; 4]) -> [f64; 4] {
    let (right, on) = (x, -100.0 - z);
    [
        FAR + on,
        y,
        -100.0 + right,
        angle - 0.5 * std::f64::consts::PI,
    ]
}

#[test]
fn a_player_put_far_away_stands_on_the_floor_there() {
    let floor = brush("there", [FAR, -8.0, 0.0], [1000.0, 16.0, 1000.0], "");
    let (mut w, mut s) = play(&[floor], &[]);
    run(&mut s, &mut w, 60);
    let y = s.players.body.pos.y;
    // Between two ticks, as the console does, and falling fast.
    put(&mut s, [FAR, f64::from(y), 0.0]);
    s.players.body.velocity.y = -900.0;
    run(&mut s, &mut w, 1);
    assert!(live(&w, "there"));
    assert!(
        (s.players.body.pos.y - y).abs() < 1.0,
        "{:?}",
        s.players.body.pos
    );
}

#[test]
fn a_cutscene_has_the_world_round_its_camera() {
    let dir = std::env::temp_dir().join(format!("fio-big-world-edges-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("cutscenes")).unwrap();
    let key = |t: f64| format!(r#"{{"time":{t},"pos":[{FAR},100,0],"yaw":0,"pitch":0,"fov":90}}"#);
    let film = format!(
        r#"{{"version":2,"name":"film","actors":[{{"id":"wolf"}},{{"id":"torch"}}],"camera":[{},{}],"actor_tracks":{{"wolf":[{{"time":0,"pos":[{},0,0],"yaw":0}},{{"time":1,"pos":[{},0,0],"yaw":0}}]}}}}"#,
        key(0.0),
        key(1.0),
        FAR + 100.0,
        FAR + 200.0
    );
    std::fs::write(dir.join("cutscenes/film.json"), film).unwrap();
    let set = brush("set", [FAR, -8.0, 0.0], [512.0, 16.0, 512.0], "");
    let things = [
        thing(
            "logic_camera",
            "cam",
            [0.0; 3],
            r#","cutscene_file":"cutscenes/film.json""#,
        ),
        thing("monster", "wolf", [-FAR, 0.0, 0.0], ""),
    ];
    let mut w = world(&[set], &things);
    let mut s = PlaySession::start_in(&mut w, &dir).unwrap();
    run(&mut s, &mut w, 2);
    assert!(!live(&w, "set") && !live(&w, "wolf"));
    s.fire_input(&mut w, "cam", "Start", "");
    assert!(s.cutscene.active());
    for _ in 0..30 {
        run(&mut s, &mut w, 1);
        assert!(live(&w, "set") && live(&w, "wolf"));
        assert!(live(&w, "floor"), "and round the player");
    }
    run(&mut s, &mut w, 60);
    assert!(!s.cutscene.active());
    assert!(!live(&w, "set") && !live(&w, "wolf") && live(&w, "floor"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_first_switch_that_is_on_is_the_map_s() {
    let off = thing("BigWorld", "Off", [0.0; 3], r#","enabled":false"#);
    let mut w = world(&[brush("b", [FAR, 0.0, 0.0], [64.0; 3], "")], &[]);
    let big = handle(&w, "Big");
    w.remove_thing(big);
    let mut add =
        |rec: &str| w.add_thing_record(fio_json::parse(rec).unwrap().as_object().unwrap());
    let off = add(&off);
    let on = add(&thing("BigWorld", "On", [0.0; 3], RADII));
    assert_eq!(fio_sim::streaming::switch_row(&w), w.things.row(on));
    let c = fio_sim::streaming::Config::of(&w).unwrap();
    assert!(c.enabled && c.activation_radius == 1000.0);
    w.remove_thing(on);
    assert_eq!(fio_sim::streaming::switch_row(&w), w.things.row(off));
    assert!(!fio_sim::streaming::Config::of(&w).unwrap().enabled);
}

#[test]
fn a_brush_moved_in_play_is_filed_where_it_is_now() {
    let brushes = [
        brush("far", [FAR, 0.0, 0.0], [64.0; 3], ""),
        brush("near", [100.0, 0.0, 200.0], [64.0; 3], ""),
        brush("wide", [6000.0, 0.0, 0.0], [64.0; 3], ""),
    ];
    let (mut w, mut s) = play(&brushes, &[]);
    run(&mut s, &mut w, 2);
    let v3 = |p: [f64; 3]| Value::Array(p.map(Value::Float).to_vec());
    let (far, near, wide) = (handle(&w, "far"), handle(&w, "near"), handle(&w, "wide"));
    w.set_brush_field(far, "pos", v3([200.0, 0.0, 0.0]));
    w.set_brush_field(near, "pos", v3([FAR, 0.0, 0.0]));
    w.set_brush_field(wide, "size", v3([12_000.0, 64.0, 64.0]));
    run(&mut s, &mut w, 1);
    assert_eq!(
        ["far", "near", "wide"].map(|id| live(&w, id)),
        [true, false, true]
    );
}

#[test]
fn a_light_that_reaches_further_is_lit_where_it_reaches_now() {
    let lamp = |id: &str, radius: &str| {
        thing(
            "light",
            id,
            [5000.0, 0.0, 0.0],
            &format!(r#","radius":{radius}"#),
        )
    };
    let (mut w, mut s) = play(
        &[],
        &[
            lamp("lamp", "100"),
            lamp("sun", "100"),
            lamp("odd", "-5000"),
        ],
    );
    run(&mut s, &mut w, 2);
    assert!(!live(&w, "lamp"));
    let mut set = |id: &str, radius: f64| {
        let h = handle(&w, id);
        w.set_thing_property(h, "radius", Value::Float(radius));
        run(&mut s, &mut w, 1);
        live(&w, id)
    };
    assert!(!set("lamp", 300.0));
    assert!(set("lamp", 5000.0));
    // It flickers: filed for as far as it ever reached.
    assert!(set("lamp", 100.0) && set("lamp", 5000.0));
    // Over the whole world, and with no radius at all.
    assert!(set("sun", 1.0e6));
    assert!(!set("odd", f64::NAN) && !set("odd", -1.0));
    put(&mut s, [5000.0, 48.0, 0.0]);
    run(&mut s, &mut w, 2);
    assert!(live(&w, "odd"), "it is in the cell it stands in");
}

#[test]
fn a_radius_that_is_none_is_the_default_s() {
    use fio_sim::streaming::Config;
    for bad in ["0", "-512", "\"nan\""] {
        let text = format!(r#"{{"activation_radius":{bad},"deactivation_radius":{bad}}}"#);
        let c = Config::from_props(fio_json::parse(&text).unwrap().as_object().unwrap());
        let radii = (c.activation_radius, c.deactivation_radius);
        assert_eq!(radii, (2048.0, 2048.0), "{bad}");
    }
}

/// While it is live nobody asks how far it reaches; as it is left it is.
#[test]
fn a_light_made_larger_while_it_is_near_is_not_left_dark() {
    let (mut w, mut s) = play(&[], &[thing("light", "lamp", [0.0; 3], r#","radius":100"#)]);
    run(&mut s, &mut w, 2);
    let h = handle(&w, "lamp");
    w.set_thing_property(h, "radius", Value::Float(6000.0));
    for (x, lit) in [
        (3000.0, true),
        (6000.0, true),
        (9000.0, false),
        (5000.0, true),
    ] {
        put(&mut s, [x, 48.0, 0.0]);
        run(&mut s, &mut w, 2);
        assert_eq!(live(&w, "lamp"), lit, "{x}");
    }
}

#[test]
fn one_barrel_gone_and_another_come_are_told_apart() {
    let barrel = |id: &str| {
        thing(
            "prop_physics",
            id,
            [0.0, 0.0, 200.0],
            r#","explosive":true"#,
        )
    };
    let (mut w, mut s) = play(&[], &[barrel("a"), barrel("b")]);
    let (a, b) = (handle(&w, "a"), handle(&w, "b"));
    assert_eq!(s.explosions.explosives(&w), [a, b]);
    w.remove_thing(a);
    let mut add =
        |rec: &str| w.add_thing_record(fio_json::parse(rec).unwrap().as_object().unwrap());
    let c = add(&barrel("c"));
    assert_eq!(s.explosions.explosives(&w), [b, c]);
    let mut add =
        |rec: &str| w.add_thing_record(fio_json::parse(rec).unwrap().as_object().unwrap());
    let (d, _) = (add(&barrel("d")), add(&thing("prop", "p", [0.0; 3], "")));
    w.remove_thing(d);
    w.remove_thing(b);
    assert_eq!(s.explosions.explosives(&w), [c]);
    assert_eq!(s.explosions.scans, 1, "every thing is read once");
}

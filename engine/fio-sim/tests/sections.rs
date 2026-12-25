//! Sections: what is of one, what switches it, and what comes back.

use fio_json::Value;
use fio_sim::input::{Keys, TickInput};
use fio_sim::sections::Sections;
use fio_sim::PlaySession;
use fio_world::spatial::TIER_DORMANT;
use fio_world::{Handle, ObjectRef, World};

fn world(brushes: &str, things: &str) -> World {
    let doc = format!(
        r#"{{"version":5,"mass_unit":"kg","brushes":[{brushes}],"things":[
            {{"type":"playerstart","pos":[0,52,-600],"properties":{{"id":"start","primary":true,"angle":270}}}}{things}]}}"#
    );
    World::from_level(&fio_json::parse(&doc).unwrap()).unwrap()
}

fn brush(id: &str, lo: [i32; 3], hi: [i32; 3], more: &str) -> String {
    let pos: [f64; 3] = std::array::from_fn(|k| f64::from(lo[k] + hi[k]) / 2.0);
    let size: [i32; 3] = std::array::from_fn(|k| hi[k] - lo[k]);
    format!(r#"{{"id":"{id}","name":"{id}","pos":{pos:?},"size":{size:?}{more}}}"#)
}

fn section(id: &str, lo: [i32; 3], hi: [i32; 3], more: &str) -> String {
    brush(id, lo, hi, &format!(r#","is_section":true{more}"#))
}

fn thing(kind: &str, id: &str, at: [i32; 3], more: &str) -> String {
    format!(
        r#",{{"type":"{kind}","pos":{at:?},"properties":{{"type":"{kind}","id":"{id}","name":"{id}"{more}}}}}"#
    )
}

/// A connection list that fires `input` at `target`.
fn wire(output: &str, target: &str, input: &str) -> String {
    format!(
        r#""io_connections":[{{"output":"{output}","target":"{target}","input":"{input}","parameter":"","delay":0,"fire_once":false}}]"#
    )
}

fn of(w: &World, id: &str) -> ObjectRef {
    w.lookup_id(id).unwrap_or_else(|| panic!("no {id}"))
}

fn brush_of(w: &World, id: &str) -> Handle {
    match of(w, id) {
        ObjectRef::Brush(h) => h,
        ObjectRef::Thing(_) => panic!("{id} is a thing"),
    }
}

/// Whether `id` is there: not hidden by its sections or anything else.
fn there(w: &World, id: &str) -> bool {
    !w.is_hidden(of(w, id))
}

fn off_by_section(w: &World, id: &str) -> bool {
    match of(w, id) {
        ObjectRef::Brush(h) => w.brushes.is_section_off(w.brushes.row(h).unwrap()),
        ObjectRef::Thing(h) => w.things.is_section_off(w.things.row(h).unwrap()),
    }
}

fn walking() -> TickInput {
    TickInput {
        keys: Keys::W,
        ..TickInput::default()
    }
}

const CRATE: &str = r#","model_path":"m.obj","mass":5,"physics_enabled":true,"no_collision":false,"collision_size":[16,16,16]"#;

/// Two floors of a building with a stair between: the lower from 0 up, the
/// upper from 144. The player starts on the lower and walks (+z) up.
fn floors(auto: bool, more_brushes: &str, more_things: &str) -> World {
    let auto = format!(r#","section_auto":{auto}"#);
    let mut b = vec![
        brush("lower_floor", [-800, -16, -800], [800, 0, 800], ""),
        brush("upper_floor", [-800, 128, 144], [800, 144, 800], ""),
        brush("lower_wall", [-800, 0, -800], [-784, 100, 800], ""),
        brush("upper_wall", [-800, 144, -800], [-784, 300, 800], ""),
        section("Lower", [-800, -32, -800], [800, 130, 800], &auto),
        section("Upper", [-800, 130, -800], [800, 400, 800], &auto),
    ];
    for i in 0..9 {
        let z = -144 + 32 * i;
        let id = format!("step{i}");
        b.push(brush(&id, [-64, 0, z], [64, 16 * (i + 1), z + 32], ""));
    }
    let t = [
        thing("light", "lower_lamp", [200, 100, 0], r#","radius":300"#),
        thing("light", "upper_lamp", [200, 250, 400], r#","radius":300"#),
        thing(
            "monster",
            "lower_guard",
            [500, 96, 500],
            r#","triggered":true,"sprite_height":192"#,
        ),
        thing(
            "monster",
            "upper_guard",
            [500, 240, 500],
            r#","triggered":true,"sprite_height":192"#,
        ),
        thing("prop_physics", "lower_crate", [300, 8, 300], CRATE),
        thing("prop_physics", "upper_crate", [300, 152, 300], CRATE),
        thing("logic_relay", "upper_relay", [0, 200, 0], ""),
        thing("path_node", "upper_node", [0, 200, 0], ""),
    ];
    let mut b = b.join(",");
    b.push_str(more_brushes);
    world(&b, &(t.concat() + more_things))
}

const UPPER: [&str; 5] = [
    "upper_floor",
    "upper_wall",
    "upper_lamp",
    "upper_guard",
    "upper_crate",
];
const LOWER: [&str; 5] = [
    "lower_floor",
    "lower_wall",
    "lower_lamp",
    "lower_guard",
    "lower_crate",
];

/// Which of the two floors is there, everything on each alike.
fn floors_there(w: &World) -> [bool; 2] {
    [LOWER, UPPER].map(|floor| {
        // (Its slab is of the floor above too.)
        let own = &floor[1..];
        let on = there(w, own[0]);
        for id in own {
            assert_eq!(there(w, id), on, "{id} is as its floor is");
        }
        on
    })
}

#[test]
fn what_touches_the_box_is_of_it_and_overlaps_stay_while_one_is_on() {
    let b = [
        section("A", [0, 0, 0], [100, 100, 100], ""),
        section("B", [80, 0, 0], [200, 100, 100], ""),
        brush("in_a", [10, 10, 10], [20, 20, 20], ""),
        brush("in_both", [70, 10, 10], [90, 20, 20], ""),
        brush("in_b", [150, 10, 10], [160, 20, 20], ""),
        brush("against_a", [-10, 0, 0], [0, 100, 100], ""),
        brush("nowhere", [500, 0, 0], [510, 10, 10], ""),
        brush(
            "lift",
            [40, -300, 40],
            [50, -290, 50],
            r#","is_mover":true,"direction":[0,1,0],"distance":400"#,
        ),
    ]
    .join(",");
    let t = [
        thing("light", "lamp_a", [50, 50, 50], ""),
        thing("light", "lamp_both", [90, 50, 50], ""),
        thing("logic_state", "state", [50, 50, 50], ""),
        thing("logic_timer", "timer", [50, 50, 50], ""),
        thing("path_node", "node", [50, 50, 50], ""),
        thing(
            "BigWorldSettings",
            "settings",
            [50, 50, 50],
            r#","enabled":false"#,
        ),
        thing("monster", "monster", [50, 50, 50], ""),
    ];
    let mut w = world(&b, &t.concat());
    let before = w.to_level();
    let mut s = Sections::new(&w);
    let (a, b) = (brush_of(&w, "A"), brush_of(&w, "B"));
    let of_a: Vec<ObjectRef> = s.get(a).unwrap().members().collect();
    let expected = ["in_a", "in_both", "lift", "lamp_a", "lamp_both", "monster"];
    assert_eq!(of_a, expected.map(|id| of(&w, id)));
    let both: Vec<Handle> = s.sections_of(of(&w, "in_both")).collect();
    assert_eq!(both, [a, b]);

    assert!(s.set(&mut w, a, false));
    assert!(!s.set(&mut w, a, false), "it was off");
    for id in ["in_a", "lift", "lamp_a", "monster"] {
        assert!(!there(&w, id), "{id}");
    }
    let stay = ["state", "timer", "node", "settings", "start", "A", "B"];
    for id in stay
        .iter()
        .chain(&["in_both", "lamp_both", "in_b", "against_a", "nowhere"])
    {
        assert!(there(&w, id), "{id}");
    }
    let monster = w.things.row(match of(&w, "monster") {
        ObjectRef::Thing(h) => h,
        _ => unreachable!(),
    });
    assert_eq!(w.things.tier[monster.unwrap()], TIER_DORMANT);
    assert!(w.things.disabled(monster.unwrap()));

    s.set(&mut w, b, false);
    for id in ["in_both", "lamp_both", "in_b"] {
        assert!(!there(&w, id), "{id}");
    }
    s.set(&mut w, a, true);
    assert!(there(&w, "in_both") && there(&w, "lamp_a") && !there(&w, "in_b"));
    assert_eq!(w.things.tier[monster.unwrap()], fio_world::spatial::NO_TIER);
    assert_eq!(w.to_level(), before, "no record is written");
    s.release(&mut w);
    assert_eq!(w.section_off(), 0);
    assert!(there(&w, "in_b"));
}

#[test]
fn a_trigger_switches_a_section_and_is_there_to_do_it_again() {
    let on = r#","is_trigger":true,"trigger_type":"Multiple","trigger_poll_interval":0.25,"#;
    let pad = |id: &str, z: i32, wires: String| {
        let more = format!("{on}{wires}");
        ",".to_string() + &brush(id, [-40, 0, z], [40, 64, z + 40], &more)
    };
    // One by way of a relay; both stand in what they switch off.
    let b = pad("off_pad", -500, wire("OnTrigger", "relay", "Trigger"))
        + &pad("on_pad", -300, wire("OnTrigger", "Lower", "TurnOn"))
        + &pad("plain_pad", -400, wire("OnTrigger", "upper_lamp", "Toggle"));
    let relay = format!(
        r#",{{"type":"logic_relay","pos":[0,20,0],"properties":{{"type":"logic_relay","id":"relay","name":"relay"}},{}}}"#,
        wire("OnTrigger", "Upper", "TurnOff")
    );
    let mut w = floors(false, &b, &relay);
    let mut s = PlaySession::start(&mut w).unwrap();
    s.gameplay.state.outputs = Some(Vec::new());
    assert_eq!(floors_there(&w), [true, true]);
    let walk = walking();
    for _ in 0..60 {
        s.step(&mut w, &walk);
        if !there(&w, "upper_wall") {
            break;
        }
    }
    assert_eq!(floors_there(&w), [true, false], "walked into the trigger");
    let fired = |s: &PlaySession, output: &str| {
        let all = s.gameplay.state.outputs.as_ref().unwrap();
        all.iter().filter(|o| o.1 == output).count()
    };
    assert_eq!((fired(&s, "OnTurnedOff"), fired(&s, "OnTurnedOn")), (1, 0));

    s.fire_input(&mut w, "Upper", "TurnOff", "");
    assert_eq!(fired(&s, "OnTurnedOff"), 1, "no change, nothing told");
    s.fire_input(&mut w, "Upper", "Toggle", "");
    assert_eq!(floors_there(&w), [true, true]);
    assert_eq!(fired(&s, "OnTurnedOn"), 1);
    s.fire_input(&mut w, "Upper", "Toggle", "");
    assert_eq!(floors_there(&w), [true, false]);
    s.fire_input(&mut w, "Upper", "TurnOn", "");
    assert_eq!(s.gameplay.state.unported_inputs, 0);

    s.fire_input(&mut w, "Lower", "TurnOff", "");
    assert!(there(&w, "off_pad") && there(&w, "on_pad"), "wired to one");
    assert!(!there(&w, "plain_pad") && !there(&w, "lower_wall"));
    s.stop(&mut w);
    assert_eq!(w.section_off(), 0);
    assert_eq!(floors_there(&w), [true, true]);
}

/// The player walks from the lower floor up the stair to the upper, and is
/// put back: each floor is there while a player is on it or between.
fn walked(w: &mut World, live: &dyn Fn(&World) -> bool) {
    let mut s = PlaySession::start(w).unwrap();
    assert_eq!(floors_there(w), [true, false], "as Play starts");
    let walk = walking();
    let mut seen = vec![floors_there(w)];
    for _ in 0..600 {
        s.step(w, &walk);
        let now = floors_there(w);
        if seen.last() != Some(&now) {
            seen.push(now);
        }
        assert!(live(w));
        if s.players[0].pos()[2] > 400.0 {
            break;
        }
    }
    assert_eq!(seen, [[true, false], [true, true], [false, true]]);
    assert!(there(w, "upper_floor") && !there(w, "lower_floor"));
    assert!(s.players[0].pos()[1] > 144.0, "it stands upstairs");
    // Between two sections nobody sees anything go.
    let up = |s: &mut PlaySession, y: f32| {
        s.players[0].body.pos.y = y;
        s.players[0].body.velocity = Default::default();
    };
    up(&mut s, 900.0);
    s.tick_on(w);
    assert_eq!(floors_there(w), [false, true], "in none: as it was");
    s.players[0].body.pos = fio_math::Vec3::new(0.0, 52.0, -600.0);
    s.tick_on(w);
    assert_eq!(floors_there(w), [true, false], "put back down");
    s.stop(w);
    assert_eq!(floors_there(w), [true, true]);
}

#[test]
fn automatic_floors_are_there_while_a_player_is_on_them() {
    let mut w = floors(true, "", "");
    walked(&mut w, &|_| true);
}

const FAR: &str = r#",{"id":"far","name":"far","pos":[20000,200,0],"size":[64,64,64]},{"id":"far_upper","name":"far_upper","pos":[20000,8,500],"size":[64,64,64]}"#;
const BIG: &str = r#",{"type":"BigWorldSettings","pos":[0,0,0],"properties":{"id":"big","activation_radius":2048,"deactivation_radius":2560,"sim_near_radius":1024}}"#;

#[test]
fn automatic_floors_work_with_streaming_which_keeps_its_own() {
    let mut w = floors(true, FAR, BIG);
    walked(&mut w, &|w| {
        !there(w, "far") && !off_by_section(w, "far") && !there(w, "far_upper")
    });
}

/// A section across a world that streams: on, it brings back what is near and
/// nothing of what the streaming has away.
#[test]
fn what_the_streaming_has_away_stays_away() {
    let wing = ",".to_string() + &section("Wing", [600, -100, -700], [30_000, 500, 700], "");
    let mut w = floors(false, &(FAR.to_string() + &wing), BIG);
    let mut s = PlaySession::start(&mut w).unwrap();
    let far = |w: &World| {
        let r = w.brushes.row(brush_of(w, "far")).unwrap();
        (w.brushes.is_streamed_away(r), w.brushes.is_section_off(r))
    };
    assert_eq!(far(&w), (true, false));
    s.fire_input(&mut w, "Wing", "TurnOff", "");
    assert_eq!(far(&w), (true, true));
    for _ in 0..5 {
        s.tick_on(&mut w);
    }
    s.fire_input(&mut w, "Wing", "TurnOn", "");
    assert_eq!(far(&w), (true, false));
    assert!(!there(&w, "far"));
    // The streaming goes on while it is off, and has the last word on each.
    s.fire_input(&mut w, "Wing", "TurnOff", "");
    s.players[0].body.pos = fio_math::Vec3::new(20_000.0, 300.0, 0.0);
    s.tick_on(&mut w);
    assert_eq!(far(&w), (false, true));
    s.fire_input(&mut w, "Wing", "TurnOn", "");
    assert!(there(&w, "far"));
    s.stop(&mut w);
    assert_eq!(far(&w), (false, false));
}

/// Bodies and monsters are as they were when their section comes back.
#[test]
fn bodies_and_monsters_come_back_as_they_were() {
    let mut w = floors(
        false,
        &(",".to_string()
            + &brush(
                "block",
                [100, 144, 600],
                [132, 176, 632],
                r#","is_physics":true"#,
            )),
        "",
    );
    let mut s = PlaySession::start(&mut w).unwrap();
    for _ in 0..200 {
        s.tick_on(&mut w);
    }
    let state = |w: &World, s: &PlaySession| {
        let row = |id: &str| match of(w, id) {
            ObjectRef::Thing(h) => w.things.row(h).unwrap(),
            _ => unreachable!(),
        };
        let (c, m) = (row("upper_crate"), row("upper_guard"));
        let block = s.props.brush_poses.get(brush_of(w, "block"));
        (
            [w.things.pos[c], w.things.pos[m]],
            [w.things.props[c].clone(), w.things.props[m].clone()],
            format!("{block:?}"),
        )
    };
    let before = state(&w, &s);
    let live = s.props.things.len();
    s.fire_input(&mut w, "Upper", "TurnOff", "");
    s.tick_on(&mut w);
    assert_eq!(s.props.things.len(), live - 1, "the crate's body is stowed");
    for _ in 0..120 {
        s.tick_on(&mut w);
    }
    assert!(state(&w, &s) == before, "nothing of it moves or changes");
    s.fire_input(&mut w, "Upper", "TurnOn", "");
    for _ in 0..60 {
        s.tick_on(&mut w);
    }
    assert_eq!(s.props.things.len(), live);
    let after = state(&w, &s);
    for (a, b) in after.0.iter().zip(before.0) {
        assert!((*a - b).length() < 0.05, "{a:?} {b:?}");
    }
    assert_eq!(after.1[1], before.1[1], "the monster");
    s.stop(&mut w);
}

/// What was falling as its section went hangs there, and falls on after.
#[test]
fn what_was_falling_goes_on_when_its_section_is_back() {
    let block = r#","is_physics":true"#;
    let block = ",".to_string() + &brush("block", [100, 300, 600], [132, 332, 632], block);
    let mut w = floors(
        false,
        &block,
        &thing("prop_physics", "box", [300, 350, 600], CRATE),
    );
    let mut s = PlaySession::start(&mut w).unwrap();
    let height = |w: &World, s: &PlaySession| {
        let ObjectRef::Thing(h) = of(w, "box") else {
            unreachable!()
        };
        let block = s.props.brush_poses.get(brush_of(w, "block"));
        let crate_ = w.things.pos[w.things.row(h).unwrap()].y;
        [crate_, block.map_or(316.0, |b| b.centre[1])]
    };
    for _ in 0..10 {
        s.tick_on(&mut w);
    }
    let [a, b] = height(&w, &s);
    assert!((300.0..350.0).contains(&a) && (270.0..316.0).contains(&b));
    s.fire_input(&mut w, "Upper", "TurnOff", "");
    for _ in 0..120 {
        s.tick_on(&mut w);
    }
    assert_eq!(height(&w, &s), [a, b]);
    s.fire_input(&mut w, "Upper", "TurnOn", "");
    for _ in 0..240 {
        s.tick_on(&mut w);
    }
    let [a, b] = height(&w, &s);
    assert!((a - 152.0).abs() < 1.0, "the crate is on the floor: {a}");
    assert!((b - 160.0).abs() < 1.0, "and the block: {b}");
    s.stop(&mut w);
}

/// A player and a shot go through what is off, solid models and curves too.
#[test]
fn nothing_that_is_off_stops_a_player() {
    let drum = r#","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","no_collision":false,"collision_shape":"aabb""#;
    let across = |b: &str, t: &str| {
        let mut w = world(
            &(brush("floor", [-800, -16, -800], [800, 0, 800], "")
                + ","
                + &section("Room", [-300, 4, -400], [300, 300, -100], "")
                + b),
            t,
        );
        let mut s = PlaySession::start(&mut w).unwrap();
        let walk = walking();
        let reached = |s: &mut PlaySession, w: &mut World| {
            s.players[0].body.pos = fio_math::Vec3::new(0.0, 52.0, -600.0);
            for _ in 0..180 {
                s.step(w, &walk);
            }
            s.players[0].pos()[2]
        };
        let on = reached(&mut s, &mut w);
        let models = |s: &PlaySession| {
            let along = s
                .grid
                .scenery_along([0.0, 50.0, -600.0], [0.0, 0.0, 1.0], 600.0);
            along.len()
        };
        let all = models(&s);
        s.fire_input(&mut w, "Room", "TurnOff", "");
        assert_eq!(models(&s), 0, "for shots");
        let off = reached(&mut s, &mut w);
        s.fire_input(&mut w, "Room", "TurnOn", "");
        assert_eq!(models(&s), all);
        let again = reached(&mut s, &mut w);
        s.stop(&mut w);
        (on, off, again)
    };
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert!(root.join("assets/models/Oil_Drum.obj").exists());
    let wall = ",".to_string() + &brush("wall", [-200, 5, -260], [200, 200, -240], "");
    let model = format!(r#"{drum},"scale":4"#);
    let points = [-95, 0, 100].map(|y| format!("[-200,{y},0],[0,{y},0],[200,{y},0]"));
    let curve = format!(
        r#","patch":{{"width":3,"height":3,"solid":true,"subdivisions":[4,4],"points":[{}]}}"#,
        points.join(",")
    );
    let curve = ",".to_string() + &brush("curve", [-200, 5, -251], [200, 200, -249], &curve);
    for (what, b, t) in [
        ("a wall", wall.as_str(), String::new()),
        ("a curve", &curve, String::new()),
        (
            "a model's box",
            "",
            thing("prop", "drum", [0, 6, -250], &model),
        ),
        (
            "a model's triangles",
            "",
            thing("prop", "drum", [0, 6, -250], &model.replace("aabb", "mesh")),
        ),
    ] {
        let (on, off, again) = across(b, &t);
        assert!(on < -220.0, "{what} stops it: {on}");
        assert!(off > -150.0, "{what} is gone: {off}");
        assert!(again < -220.0, "{what} is back: {again}");
    }
}

#[test]
fn a_saved_game_keeps_which_sections_are_on() {
    let save = |s: &mut PlaySession, w: &World| {
        let saved = Value::Object(s.capture_save(w, "m", "now"));
        let text = fio_json::dumps_compact(&saved);
        let read = fio_json::parse(&text).unwrap();
        let read = read.as_object().unwrap().clone();
        fio_format::savegame::plan(read, None, "m", true).unwrap()
    };
    let mut w = floors(false, "", "");
    let mut s = PlaySession::start(&mut w).unwrap();
    s.fire_input(&mut w, "Upper", "TurnOff", "");
    for _ in 0..30 {
        s.tick_on(&mut w);
    }
    let plan = save(&mut s, &w);
    s.fire_input(&mut w, "Upper", "TurnOn", "");
    s.fire_input(&mut w, "Lower", "TurnOff", "");
    s.tick_on(&mut w);
    s.gameplay.state.outputs = Some(Vec::new());
    s.restore_save(&mut w, plan);
    assert_eq!(floors_there(&w), [true, false]);
    let told = s.gameplay.state.outputs.as_ref().unwrap();
    assert!(
        !told.iter().any(|o| o.1.starts_with("OnTurned")),
        "{told:?}"
    );
    for _ in 0..30 {
        s.tick_on(&mut w);
    }
    assert_eq!(floors_there(&w), [true, false]);

    // Into a session just started of the same map.
    let plan = save(&mut s, &w);
    s.stop(&mut w);
    let mut s = PlaySession::start(&mut w).unwrap();
    assert_eq!(floors_there(&w), [true, true]);
    s.restore_save(&mut w, plan);
    assert_eq!(floors_there(&w), [true, false]);
    s.stop(&mut w);

    // An automatic one is as the player it put back wants it.
    let mut w = floors(true, "", "");
    let mut s = PlaySession::start(&mut w).unwrap();
    s.players[0].body.pos = fio_math::Vec3::new(300.0, 190.0, 600.0);
    s.tick_on(&mut w);
    assert_eq!(floors_there(&w), [false, true]);
    let plan = save(&mut s, &w);
    s.players[0].body.pos = fio_math::Vec3::new(0.0, 52.0, -600.0);
    s.tick_on(&mut w);
    assert_eq!(floors_there(&w), [true, false]);
    s.restore_save(&mut w, plan);
    assert_eq!(floors_there(&w), [false, true]);
    s.tick_on(&mut w);
    assert_eq!(floors_there(&w), [false, true]);
    s.stop(&mut w);
}

#[test]
fn a_section_can_begin_off_and_what_walks_into_one_is_parked() {
    let b = [
        brush("floor", [-800, -16, -800], [800, 0, 800], ""),
        section(
            "Shut",
            [-100, 0, 100],
            [100, 100, 300],
            r#","section_on":false"#,
        ),
        brush("inside", [-10, 0, 200], [10, 20, 220], ""),
    ];
    let mut w = world(&b.join(","), &thing("light", "lamp", [500, 50, 200], ""));
    let mut s = PlaySession::start(&mut w).unwrap();
    assert!(!there(&w, "inside") && there(&w, "lamp"));
    let ObjectRef::Thing(lamp) = of(&w, "lamp") else {
        unreachable!()
    };
    let put = |w: &mut World, x: f64| w.set_thing_pos(lamp, fio_math::DVec3::new(x, 50.0, 200.0));
    put(&mut w, 0.0);
    s.tick_on(&mut w);
    assert!(!there(&w, "lamp"));
    put(&mut w, 500.0);
    s.tick_on(&mut w);
    assert!(there(&w, "lamp"));
    s.stop(&mut w);
}

/// The editor hides and shows by the same switch; what is drawn, moved, put
/// back or taken away meanwhile is where it belongs, and nothing is written.
#[test]
fn the_editor_goes_on_editing_with_a_section_hidden() {
    let mut w = floors(false, "", "");
    let mut s = Sections::for_editor(&w);
    let upper = brush_of(&w, "Upper");
    s.sync(&mut w);
    let as_drawn = w.to_level();
    s.set(&mut w, upper, false);
    assert_eq!(floors_there(&w), [true, false]);
    assert_eq!(w.to_level(), as_drawn);
    assert!(!s.sync(&mut w), "nothing was edited");

    // A wall is moved up, and back by an undo step's own way.
    let wall = brush_of(&w, "lower_wall");
    let was = w.brushes.record(wall).unwrap().clone();
    let v3 = |p: [f64; 3]| Value::Array(p.map(Value::Float).to_vec());
    w.set_brush_field(wall, "pos", v3([0.0, 300.0, 0.0]));
    assert!(s.sync(&mut w));
    assert!(!there(&w, "lower_wall"));
    assert!(!w.brushes.record(wall).unwrap().contains_key("hidden"));
    w.replace_brush_record(wall, was);
    s.sync(&mut w);
    assert!(there(&w, "lower_wall"));

    // Taken out and put back.
    let lamp = of(&w, "upper_lamp");
    let ObjectRef::Thing(h) = lamp else {
        unreachable!()
    };
    let rec = w.remove_thing(h).unwrap();
    assert!(!fio_json::dumps_compact(&Value::Object(rec.clone())).contains("hidden"));
    s.sync(&mut w);
    w.add_thing_record(&rec);
    s.sync(&mut w);
    assert!(!there(&w, "upper_lamp"));

    // A trigger is wired to a section, by a relay: it is there again.
    let mut pad = fio_json::parse(&brush(
        "pad",
        [0, 200, 0],
        [64, 264, 64],
        r#","is_trigger":true"#,
    ));
    let h = w.add_brush(pad.as_mut().unwrap().as_object().unwrap().clone());
    s.sync(&mut w);
    assert!(!there(&w, "pad"));
    let wires = |to: &str, input: &str| {
        let text = format!("{{{}}}", wire("OnTrigger", to, input));
        fio_json::parse(&text)
            .unwrap()
            .get("io_connections")
            .unwrap()
            .clone()
    };
    w.set_brush_field(h, "io_connections", wires("upper_relay", "Trigger"));
    s.sync(&mut w);
    assert!(!there(&w, "pad"));
    let ObjectRef::Thing(relay) = of(&w, "upper_relay") else {
        unreachable!()
    };
    w.set_thing_io(relay, wires("Lower", "Toggle").as_array().unwrap().clone());
    s.sync(&mut w);
    assert!(there(&w, "pad"));

    // The box is made lower, taken away, and drawn again.
    w.set_brush_field(upper, "pos", v3([0.0, 2000.0, 0.0]));
    s.sync(&mut w);
    assert_eq!(floors_there(&w), [true, true]);
    assert_eq!(s.is_on(upper), Some(false));
    let rec = w.remove_brush(upper).unwrap();
    s.sync(&mut w);
    assert_eq!((s.iter().count(), w.section_off()), (1, 0));
    let again = w.add_brush(rec);
    s.sync(&mut w);
    assert_eq!(s.is_on(again), Some(true));

    // Play has its own; the editor's is put back after it.
    let lower = brush_of(&w, "Lower");
    s.set(&mut w, lower, false);
    let mut play = PlaySession::start(&mut w).unwrap();
    assert_eq!(floors_there(&w), [true, true]);
    play.tick_on(&mut w);
    play.stop(&mut w);
    s.sync(&mut w);
    s.apply(&mut w);
    assert_eq!(floors_there(&w), [false, true]);
    s.release(&mut w);
    assert_eq!(w.section_off(), 0);
}

#[test]
fn a_map_without_sections_has_nothing_of_them() {
    let mut w = world(&brush("floor", [-800, -16, -800], [800, 0, 800], ""), "");
    let mut e = Sections::for_editor(&w);
    let mut count = || {
        fio_prof::tally::begin();
        assert!(!e.sync(&mut w));
        w.unpark_sections();
        fio_prof::tally::take()
    };
    assert!(count().is_empty(), "nothing looked at");
    let mut s = PlaySession::start(&mut w).unwrap();
    s.tick_on(&mut w);
    assert!(s.sections().is_none());
    s.stop(&mut w);
}

/// Every player counts: a floor goes when the last of them has left it.
#[test]
fn a_floor_is_there_for_whichever_player_is_on_it() {
    let mut w = floors(true, "", "");
    let mut s = PlaySession::start(&mut w).unwrap();
    s.add_player(&w).unwrap();
    let below = fio_math::Vec3::new(0.0, 52.0, -600.0);
    let above = fio_math::Vec3::new(300.0, 190.0, 600.0);
    for (at, there) in [
        ([below, below], [true, false]),
        ([below, above], [true, true]),
        ([above, above], [false, true]),
        ([above, below], [true, true]),
        ([below, below], [true, false]),
    ] {
        for (p, at) in s.players.iter_mut().zip(at) {
            p.body.pos = at;
        }
        s.tick_on(&mut w);
        assert_eq!(floors_there(&w), there, "{at:?}");
    }
    s.stop(&mut w);
}

/// The floor a portal leads to is there while the portal may be looked
/// through, not only once a player is on it; and goes when it closes.
#[test]
fn a_floor_seen_through_a_portal_is_there() {
    let gate = |id: &str, at: [i32; 3], to: &str| {
        let more = format!(
            r#","portal_target":"{to}","width":100,"height":100,"rotation":[0,0,0],"active":true,"portal_direction":"both""#
        );
        thing("portal", id, at, &more)
    };
    let gates = gate("In", [0, 50, -400], "Out") + &gate("Out", [300, 200, 600], "In");
    let mut w = floors(true, "", &gates);
    let mut s = PlaySession::start(&mut w).unwrap();
    s.tick_on(&mut w);
    assert_eq!(floors_there(&w), [true, true], "as Play starts");
    s.fire_input(&mut w, "In", "Disable", "");
    for _ in 0..3 {
        s.tick_on(&mut w);
    }
    assert_eq!(floors_there(&w), [true, false], "closed");
    s.fire_input(&mut w, "In", "Enable", "");
    for _ in 0..3 {
        s.tick_on(&mut w);
    }
    assert_eq!(floors_there(&w), [true, true], "open again");
    // Too far away to look through.
    s.players.body.pos = fio_math::Vec3::new(0.0, 52.0, -6000.0);
    s.tick_on(&mut w);
    assert_eq!(floors_there(&w), [true, false], "far from it");
    s.stop(&mut w);
}

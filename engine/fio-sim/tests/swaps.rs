//! LogicSwap in Play: a look as Play starts and at any input, what swapped
//! props collide as, Stop, and saved games.

use std::path::Path;

use fio_json::{Map, Value};
use fio_sim::input::TickInput;
use fio_sim::PlaySession;
use fio_world::{ObjectRef, World};

const DRUM: &str = "assets/models/Oil_Drum.obj";
const TREE: &str = "assets/models/LowPoly_Tree_v1.obj";

/// Two looks for the carpet, the picture, the drums and the two strings of
/// flags; `rest`: more of the LogicSwap's record, `looks`: more looks.
fn text(rest: &str, looks: &str, things: &str) -> String {
    format!(
        r#"{{"version":5,"mass_unit":"kg","brushes":[
        {{"name":"floor","id":"floor","pos":[0,-8,0],"size":[2048,16,2048],"textures":{{"top":"carpet_orange.webp","down":"wood.png"}}}}],
        "visgroups":[{{"id":"g1","name":"Up","visible":true,"ids":["f1"]}},{{"id":"g2","name":"Down","visible":true,"ids":["f2"]}}],
        "things":[
        {{"type":"playerstart","pos":[0,40,-600],"properties":{{"type":"playerstart","name":"start","id":"start","primary":true,"angle":0}}}},
        {{"type":"decal","pos":[0,40,0],"properties":{{"type":"decal","name":"medal","id":"medal","texture":"medal_orange.webp"}}}},
        {{"type":"prop","pos":[400,0,0],"properties":{{"type":"prop","name":"still","id":"still","model_path":"{DRUM}"}}}},
        {{"type":"prop_physics","pos":[-400,1,0],"properties":{{"type":"prop_physics","name":"body","id":"body","model_path":"{DRUM}","physics_enabled":true,"mass":20}}}},
        {{"type":"decal","pos":[0,90,0],"properties":{{"type":"decal","name":"f1","id":"f1","texture":"flag.png"}}}},
        {{"type":"decal","pos":[0,95,0],"properties":{{"type":"decal","name":"f2","id":"f2","texture":"flag.png"}}}},
        {{"type":"logic_state","pos":[0,0,0],"properties":{{"type":"logic_state","name":"Said","id":"said"}}}},
        {{"type":"logic_state","pos":[0,0,0],"properties":{{"type":"logic_state","name":"Story","id":"story","store_name":"Tale","initial_data":{{"visits":0}}}}}}{things},
        {{"type":"logic_swap","pos":[0,0,0],"properties":{{"type":"logic_swap","name":"Theme","id":"theme"{rest},
            "targets":["floor","medal","still","body"],
            "looks":[{{"name":"Orange","rows":[{{"what":"show","from":"","to":"g1"}}]}},
              {{"name":"Green","rows":[
                {{"what":"texture","from":"carpet_orange.webp","to":"carpet_green.webp"}},
                {{"what":"texture","from":"medal_orange.webp","to":"medal_green.webp"}},
                {{"what":"model","from":"{DRUM}","to":"{TREE}"}},
                {{"what":"show","from":"","to":"g2"}}]}}{looks}]}},
          "io_connections":[{{"output":"OnSwapped","target":"Said","input":"SetValue","parameter":"look={{value}}","delay":0.0,"fire_once":false}}]}}]}}"#
    )
}

fn world(text: &str) -> World {
    World::from_level(&fio_json::parse(text).unwrap()).unwrap()
}

fn play(w: &mut World) -> PlaySession {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    PlaySession::start_in(w, &root).unwrap()
}

fn run(s: &mut PlaySession, w: &mut World, ticks: usize) {
    for _ in 0..ticks {
        s.step(w, &TickInput::default());
    }
}

fn rec<'w>(w: &'w World, id: &str) -> &'w Map {
    match w.lookup_id(id).unwrap() {
        ObjectRef::Brush(h) => w.brushes.record(h).unwrap(),
        ObjectRef::Thing(h) => &w.things.props[w.things.row(h).unwrap()],
    }
}

fn is(w: &World, id: &str, key: &str) -> String {
    let v = rec(w, id).get(key).and_then(Value::as_str);
    v.unwrap_or("").to_string()
}

/// Whether the map is green; it is one or the other all over.
fn green(w: &World) -> bool {
    let top = rec(w, "floor").get("textures").unwrap().get("top").unwrap();
    let is_green = top.as_str() == Some("carpet_green.webp");
    let hidden = |id: &str| rec(w, id).get("hidden").is_some_and(Value::truthy);
    let all = [
        is(w, "medal", "texture") == "medal_green.webp",
        is(w, "still", "model_path") == TREE,
        is(w, "body", "model_path") == TREE,
        hidden("f1"),
        !hidden("f2"),
    ];
    assert_eq!(all, [is_green; 5]);
    is_green
}

fn said(s: &PlaySession, w: &World) -> String {
    let state = s.logic_state(w.lookup_id("said").unwrap());
    let look = state.and_then(|d| d.get("look").cloned());
    look.map_or(String::new(), |v| fio_logic::values::format_value(&v))
}

/// How high the solid scenery and bodies stand where the still drum and the
/// body are.
fn heights(s: &PlaySession, w: &World) -> [f64; 2] {
    let of = s.grid.scenery().iter().map(|c| c.bounds[4]);
    let still = of.fold(0.0, f64::max);
    let ObjectRef::Thing(h) = w.lookup_id("body").unwrap() else {
        panic!()
    };
    let row = s.props.row_of(h).expect("a body");
    [still, s.props.soma.rows.half[row][1] * 2.0]
}

#[test]
fn play_begins_with_a_look_each_time_and_stop_gives_the_map_back() {
    let mut w = world(&text("", "", ""));
    let made = w.to_level();
    let mut greens = 0;
    for roll in 0..40 {
        w.play_roll = Some(roll);
        let s = play(&mut w);
        let now = green(&w);
        greens += usize::from(now);
        assert_eq!(said(&s, &w), if now { "Green" } else { "Orange" });
        let tall = heights(&s, &w);
        assert_eq!(tall.map(|t| t > 100.0), [now; 2], "{tall:?}");
        s.stop(&mut w);
        assert_eq!(w.to_level(), made);
    }
    assert!((10..=30).contains(&greens), "{greens} of 40");
}

#[test]
fn an_input_swaps_and_what_is_swapped_collides_as_it_looks() {
    let mut w = world(&text(r#","on_play":false"#, "", ""));
    let made = w.to_level();
    let mut s = play(&mut w);
    let hidden = |w: &World, id: &str| rec(w, id).get("hidden").is_some_and(Value::truthy);
    assert!(!hidden(&w, "f1") && !hidden(&w, "f2"), "as made");
    run(&mut s, &mut w, 5);
    assert_eq!(said(&s, &w), "");
    for (input, parameter, now) in [
        ("SwapTo", "green", true),
        ("SwapTo", "1", false),
        ("Next", "", true),
        ("Next", "", false),
        ("SwapTo", "2", true),
        ("SwapTo", "nothing of the kind", true),
    ] {
        s.fire_input(&mut w, "Theme", input, parameter);
        assert_eq!(green(&w), now, "{input} {parameter}");
        assert_eq!(said(&s, &w), if now { "Green" } else { "Orange" });
        run(&mut s, &mut w, 3);
        let tall = heights(&s, &w);
        assert_eq!(tall.map(|t| t > 100.0), [now; 2], "{input}: {tall:?}");
        assert_eq!(s.grid.scenery().len(), 1);
    }
    s.fire_input(&mut w, "Theme", "Disable", "");
    s.fire_input(&mut w, "Theme", "Next", "");
    assert!(green(&w));
    s.fire_input(&mut w, "Theme", "Restore", "");
    assert!(!hidden(&w, "f1") && !hidden(&w, "f2"), "as made");
    assert_eq!(is(&w, "still", "model_path"), DRUM);
    // Whatever a Stop keeps of what Play did, the looks are the map's.
    s.fire_input(&mut w, "Theme", "Enable", "");
    s.fire_input(&mut w, "Theme", "SwapTo", "Green");
    s.fire_input(&mut w, "Theme", "Enable", "");
    s.stop(&mut w);
    assert_eq!(w.to_level(), made);
}

#[test]
fn a_moved_prop_is_swapped_where_it_is_and_none_closes_on_a_player() {
    let mut w = world(&text(r#","on_play":false"#, "", ""));
    let mut s = play(&mut w);
    let ObjectRef::Thing(body) = w.lookup_id("body").unwrap() else {
        panic!()
    };
    s.place_thing(&mut w, body, [-300.0, 1.0, 300.0]);
    run(&mut s, &mut w, 5);
    s.fire_input(&mut w, "Theme", "SwapTo", "Green");
    run(&mut s, &mut w, 5);
    let at = w.things.pos[w.things.row(body).unwrap()];
    assert!(
        (at.x + 300.0).abs() < 2.0 && (at.z - 300.0).abs() < 2.0,
        "{at:?}"
    );
    s.fire_input(&mut w, "Theme", "SwapTo", "Orange");
    // Beside the still drum, where the tree would be round them.
    s.players.body.pos = fio_math::Vec3::new(460.0, 40.0, 0.0);
    s.fire_input(&mut w, "Theme", "SwapTo", "Green");
    assert_eq!(is(&w, "still", "model_path"), DRUM, "it keeps what it had");
    assert_eq!(is(&w, "body", "model_path"), TREE);
    let tall = heights(&s, &w);
    assert!(tall[0] < 100.0 && tall[1] > 100.0, "{tall:?}");
}

#[test]
fn a_look_can_be_only_for_when_something_is_so() {
    let more = r#",{"name":"Late","when":"Story.visits >= 1","rows":[{"what":"texture","from":"","to":"old.png"}]}"#;
    let mut w = world(&text("", more, ""));
    for roll in 0..10 {
        w.play_roll = Some(roll);
        let mut s = play(&mut w);
        assert_ne!(said(&s, &w), "Late");
        // It is so from now on: that look alone is picked.
        s.fire_input(&mut w, "Story", "SetValue", "visits=2");
        s.fire_input(&mut w, "Theme", "Swap", "");
        assert_eq!(said(&s, &w), "Late");
        assert_eq!(is(&w, "medal", "texture"), "old.png");
        // And in the next world, which its values go along to.
        let kept = s.kept_stores(&w).to_next_world();
        s.stop(&mut w);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut s =
            PlaySession::start_with_stores(&mut w, &root, &mut Default::default(), None, &kept)
                .unwrap();
        assert_eq!(said(&s, &w), "Late");
        s.stop(&mut w);
    }
}

#[test]
fn a_loaded_game_has_the_looks_it_was_saved_with() {
    let mut w = world(&text("", "", ""));
    let base = w.to_level();
    for (saved, session) in [("Green", "Orange"), ("Orange", "Green"), ("", "Green")] {
        let mut s = play(&mut w);
        match saved {
            "" => s.fire_input(&mut w, "Theme", "Restore", ""),
            look => s.fire_input(&mut w, "Theme", "SwapTo", look),
        }
        run(&mut s, &mut w, 2);
        let save = s.capture_save(&w, "maps/x.json", "now");
        let was = w.to_level();
        s.stop(&mut w);

        let mut s = play(&mut w);
        s.fire_input(&mut w, "Theme", "SwapTo", session);
        run(&mut s, &mut w, 2);
        let text = fio_json::dumps_compact(&Value::Object(save));
        let read = fio_format::savegame::read_text("x.fiosave", &text).unwrap();
        let plan = fio_format::savegame::plan(read, Some(&base), "maps/x.json", false).unwrap();
        s.restore_save(&mut w, plan);
        let of = |v: &Value| -> Vec<Value> {
            let all = ["brushes", "things"].map(|k| v.get(k).unwrap().as_array().unwrap());
            let all = all.into_iter().flatten().cloned();
            let mut all: Vec<Value> = all.collect();
            // (The body may have settled.)
            for o in &mut all {
                o.as_object_mut().unwrap().remove("pos");
            }
            all
        };
        for (a, b) in of(&w.to_level()).iter().zip(&of(&was)) {
            let keys = |v: &Value| -> Map {
                v.get("properties")
                    .unwrap_or(v)
                    .as_object()
                    .unwrap()
                    .clone()
            };
            let (a, b) = (keys(a), keys(b));
            for key in ["model_path", "texture", "textures"] {
                assert_eq!(a.get(key), b.get(key), "{saved}");
            }
            assert_eq!(
                a.get("hidden").is_some_and(Value::truthy),
                b.get("hidden").is_some_and(Value::truthy)
            );
        }
        let tall = heights(&s, &w).map(|t| t > 100.0);
        assert_eq!(tall, [saved == "Green"; 2], "{saved}");
        run(&mut s, &mut w, 2);
        s.fire_input(&mut w, "Theme", "Next", "");
        assert_eq!(
            said(&s, &w),
            if saved == "Orange" { "Green" } else { "Orange" }
        );
        s.stop(&mut w);
        assert_eq!(w.to_level(), base);
    }
}

#[test]
fn each_its_own_and_dealt_and_two_with_a_target_in_common() {
    let more = format!(
        r#",{{"type":"logic_swap","pos":[0,0,0],"properties":{{"type":"logic_swap","name":"Paint","id":"paint","on_play":false,"pick":"deal","targets":["still","body"],
            "looks":[{{"name":"A","rows":[{{"what":"texture","from":"","to":"a.png"}}]}},{{"name":"B","rows":[{{"what":"texture","from":"","to":"b.png"}}]}}]}}}}"#
    );
    let mut w = world(&text(r#","on_play":false"#, "", &more));
    let mut s = play(&mut w);
    s.fire_input(&mut w, "Paint", "Swap", "");
    let both = |w: &World| ["still", "body"].map(|id| is(w, id, "texture"));
    let first = both(&w);
    let mut sorted = first.clone();
    sorted.sort();
    assert_eq!(sorted, ["a.png", "b.png"], "one of each");
    // The other swap leaves the paint, and this one the models.
    s.fire_input(&mut w, "Theme", "SwapTo", "Green");
    assert_eq!(both(&w), first);
    s.fire_input(&mut w, "Paint", "Next", "");
    assert_eq!(both(&w), [first[1].clone(), first[0].clone()]);
    assert!(green(&w));
    s.fire_input(&mut w, "Paint", "Restore", "");
    assert_eq!(both(&w), ["", ""]);
    assert!(green(&w));
}

/// A closed room (its door to the east is away) with a wall across it, a
/// drum before the wall and one behind it; the player looks north at it.
fn room(rest: &str) -> String {
    let wall = |id: &str, pos: [i32; 3], size: [i32; 3], more: &str| {
        format!(
            r#"{{"name":"{id}","id":"{id}","pos":{pos:?},"size":{size:?},"textures":{{"north":"wall.jpg","south":"wall.jpg","east":"wall.jpg","west":"wall.jpg","top":"wall.jpg","down":"wall.jpg"}}{more}}}"#
        )
    };
    let drum = |id: &str, z: i32| {
        format!(
            r#"{{"type":"prop","pos":[0,0,{z}],"properties":{{"type":"prop","name":"{id}","id":"{id}","model_path":"{DRUM}"}}}}"#
        )
    };
    format!(
        r#"{{"version":5,"mass_unit":"kg","brushes":[{},{}],"things":[
        {{"type":"playerstart","pos":[0,40,-600],"properties":{{"type":"playerstart","name":"start","id":"start","primary":true,"angle":90}}}},
        {},{},
        {{"type":"logic_state","pos":[0,0,0],"properties":{{"type":"logic_state","name":"Said","id":"said"}}}},
        {{"type":"logic_swap","pos":[0,0,0],"properties":{{"type":"logic_swap","name":"Theme","id":"theme","on_play":false,"unseen":true{rest},
          "looks":[{{"name":"Drum","rows":[]}},{{"name":"Tree","rows":[{{"what":"model","from":"","to":"{TREE}"}}]}}]}},
          "io_connections":[{{"output":"OnSwapped","target":"Said","input":"SetValue","parameter":"look={{value}}","delay":0.0,"fire_once":false}}]}}]}}"#,
        wall("floor", [0, -8, 0], [2048, 16, 2048], ""),
        wall("across", [0, 200, 0], [2048, 400, 16], ""),
        drum("near", -200),
        drum("far", 200),
    )
}

#[test]
fn it_waits_until_nobody_looks() {
    let look = |s: &mut PlaySession, at: f64| s.players.body.angle = at as _;
    let trees = |w: &World| ["near", "far"].map(|id| is(w, id, "model_path") == TREE);
    let play_with = |rest: &str| {
        let mut w = world(&room(rest));
        let s = play(&mut w);
        (w, s)
    };
    // The game's angle looks along (sin, cos): 0 is to +Z, at the drum.
    let (to, away) = (0.0, std::f64::consts::PI);

    let (mut w, mut s) = play_with(r#","targets":["near"]"#);
    look(&mut s, to);
    s.fire_input(&mut w, "Theme", "SwapTo", "Tree");
    for _ in 0..60 {
        look(&mut s, to);
        run(&mut s, &mut w, 1);
    }
    assert_eq!((trees(&w), said(&s, &w)), ([false; 2], "".into()));
    look(&mut s, away);
    run(&mut s, &mut w, 12);
    assert_eq!((trees(&w), said(&s, &w)), ([true, false], "Tree".into()));
    // What it is told last is what is done; Disable has it forget.
    look(&mut s, to);
    run(&mut s, &mut w, 1);
    s.fire_input(&mut w, "Theme", "SwapTo", "Drum");
    s.fire_input(&mut w, "Theme", "Disable", "");
    look(&mut s, away);
    run(&mut s, &mut w, 12);
    assert_eq!(trees(&w), [true, false]);

    // Behind a wall it is not seen, though they look that way.
    let (mut w, mut s) = play_with(r#","targets":["far"]"#);
    look(&mut s, to);
    s.fire_input(&mut w, "Theme", "Next", "");
    s.fire_input(&mut w, "Theme", "SwapTo", "Tree");
    run(&mut s, &mut w, 12);
    assert!(trees(&w)[1]);
    // A wall with holes in it hides nothing.
    let (mut w, mut s) = play_with(r#","targets":["far"]"#);
    s.see_through_textures.insert("wall.jpg".into());
    look(&mut s, to);
    s.fire_input(&mut w, "Theme", "SwapTo", "Tree");
    run(&mut s, &mut w, 12);
    assert_eq!(trees(&w), [false; 2]);
    // A saved game goes on waiting.
    let save = s.capture_save(&w, "maps/x.json", "now");
    s.stop(&mut w);
    let base = w.to_level();
    let mut s = play(&mut w);
    let text = fio_json::dumps_compact(&Value::Object(save));
    let read = fio_format::savegame::read_text("x.fiosave", &text).unwrap();
    let plan = fio_format::savegame::plan(read, Some(&base), "maps/x.json", false).unwrap();
    s.restore_save(&mut w, plan);
    look(&mut s, away);
    run(&mut s, &mut w, 12);
    assert_eq!(trees(&w), [false, true]);
    // All of them change at once, or none.
    let (mut w, mut s) = play_with(r#","targets":["near","far"]"#);
    look(&mut s, to);
    s.fire_input(&mut w, "Theme", "SwapTo", "Tree");
    run(&mut s, &mut w, 12);
    assert_eq!(trees(&w), [false; 2]);
    let made = world(&room(r#","targets":["near","far"]"#)).to_level();
    s.stop(&mut w);
    assert_eq!(w.to_level(), made);
}

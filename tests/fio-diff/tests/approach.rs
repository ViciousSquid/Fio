//! What a Big World makes only as the players come near it
//! (`fio_sim::PlaySession::unmade`): scenery models' collision and physics
//! bodies. Each Play here is held against one that made them all as it
//! started, tick by tick: what can be met, seen or heard may not differ.

use fio_diff::load_world_doc;
use fio_format::savegame as doc;
use fio_json::{Map, Value};
use fio_sim::input::{Keys, TickInput};
use fio_sim::PlaySession;
use fio_world::{Handle, World};

/// How far the map goes along x.
const LONG: f64 = 15_000.0;

fn root() -> std::path::PathBuf {
    fio_diff::workspace_root()
}

/// A long floor with models all the way: scenery of every shape, loose
/// bodies (some sunk in the floor, some stacked, some without a mass), a
/// clock whose relay far away works a door, a lamp and a barrel there, and
/// monsters that walk among them.
fn map(streams: bool) -> Value {
    map_with(streams, &[])
}

/// [`map`] and these: kind, name, place and properties.
fn map_with(streams: bool, more: &[(&str, &str, [f64; 3], &str)]) -> Value {
    let mut brushes = Vec::new();
    let mut things = Vec::new();
    let wire = |output: &str, target: &str, input: &str, delay: f64| {
        format!(
            r#"{{"output":"{output}","target":"{target}","input":"{input}","parameter":"","delay":{delay:?},"fire_once":false}}"#
        )
    };
    let mut thing = |kind: &str, name: &str, at: [f64; 3], props: &str, io: &str| {
        things.push(format!(
            r#"{{"type":"{kind}","pos":{at:?},"properties":{{"type":"{kind}","name":"{name}","id":"{name}"{props}}},"io_connections":[{io}]}}"#
        ));
    };
    thing(
        "playerstart",
        "Start",
        [0.0, 60.0, 0.0],
        r#","primary":true,"angle":90"#,
        "",
    );
    thing(
        "logic_timer",
        "Clock",
        [100.0, 90.0, 0.0],
        r#","interval":0.5,"timer_enabled":true,"start_on":true"#,
        &wire("OnTimer", "Relay", "Trigger", 0.0),
    );
    let relayed = [
        wire("OnTrigger", "Door", "Toggle", 0.0),
        wire("OnTrigger", "Lamp", "Toggle", 0.1),
        wire("OnTrigger", "Bomb", "Damage", 0.2),
    ];
    let relayed = relayed.join(",").replace(
        r#""input":"Damage","parameter":"""#,
        r#""input":"Damage","parameter":"30""#,
    );
    thing("logic_relay", "Relay", [9000.0, 90.0, 0.0], "", &relayed);
    thing("light", "Lamp", [9100.0, 200.0, 0.0], "", "");
    let body = r#","physics_enabled":true,"no_collision":false,"gravity":true"#;
    let drum = r#","model_path":"Oil_Drum.obj""#;
    thing(
        "prop_physics",
        "Bomb",
        [9200.0, 0.0, 300.0],
        &format!(
            r#"{drum}{body},"mass":30,"explosive":true,"explosive_health":20,"burn_time":1.0,"debris":0"#
        ),
        "",
    );
    for i in 0..48usize {
        let x = 300.0 * i as f64 - 200.0;
        let side = 130.0 * ((i % 5) as f64 - 2.0);
        let model = ["Oil_Drum.obj", "Tree low.obj", "ball.obj"][i % 3];
        let shape = ["aabb", "simple", "mesh"][i / 3 % 3];
        // (Every seventh turned; some with a size of their own.)
        let more = match i % 7 {
            0 => r#","rotation":[0,33,0]"#,
            3 => r#","collision_size":[40,60,40]"#,
            _ => "",
        };
        thing(
            "prop",
            &format!("Scenery{i}"),
            [x, 0.0, side],
            &format!(
                r#","model_path":"{model}","render_mode":"model","no_collision":false,"collision_shape":"{shape}"{more}"#
            ),
            "",
        );
        let mass = if i % 4 == 0 { "" } else { r#","mass":20"# };
        // In the floor, on it, or above it, and one on another.
        let y = [-6.0, 0.0, 50.0][i % 3];
        for (k, up) in [(0, 0.0), (1, 60.0)] {
            if k == 1 && i % 6 != 1 {
                continue;
            }
            thing(
                "prop_physics",
                &format!("Body{i}_{k}"),
                [x + 90.0, y + up, side + 60.0],
                &format!(
                    r#"{drum}{body}{mass},"rolls":{},"collision_shape":"{shape}""#,
                    i % 2 == 0
                ),
                "",
            );
        }
        if i % 4 == 2 {
            thing(
                "monster",
                &format!("M{i}"),
                [x, 60.0, side - 200.0],
                r#","awake":true"#,
                "",
            );
        }
    }
    for (kind, name, at, props) in more {
        thing(kind, name, *at, props, "");
    }
    if streams {
        thing(
            "bigworldsettings",
            "World",
            [0.0; 3],
            r#","enabled":true,"disk_streaming":false"#,
            "",
        );
    }
    for i in 0..26usize {
        let x = 600.0 * i as f64 - 600.0;
        brushes.push(format!(
            r#"{{"id":"floor{i}","pos":[{x:?},-16.0,0.0],"size":[600,32,2400],"operation":"add"}}"#
        ));
        brushes.push(format!(
            r#"{{"id":"post{i}","pos":[{x:?},64.0,-330.0],"size":[32,128,32],"operation":"add"}}"#
        ));
    }
    brushes.push(
        r#"{"id":"Door","name":"Door","pos":[9100.0,64.0,-100.0],"size":[128,128,16],"operation":"add","is_door":true,"speed":200,"distance":120,"open_time":2.0}"#
            .into(),
    );
    let text = format!(
        r#"{{"version":5,"mass_unit":"kg","brushes":[{}],"things":[{}]}}"#,
        brushes.join(","),
        things.join(",")
    );
    // (Loaded once first: what a load gives it, both have.)
    let doc = fio_json::parse(&text).unwrap();
    load_world_doc(&doc).unwrap().to_level()
}

struct Play {
    world: World,
    s: PlaySession,
}

impl Play {
    fn new(doc: &Value) -> Play {
        Play::new_in(doc, &root())
    }

    fn new_in(doc: &Value, root: &std::path::Path) -> Play {
        let mut world = load_world_doc(doc).unwrap();
        let s = PlaySession::start_in(&mut world, root).unwrap();
        Play { world, s }
    }

    /// The one everything is there for from the start.
    fn whole(doc: &Value) -> Play {
        Play::whole_in(doc, &root())
    }

    fn whole_in(doc: &Value, root: &std::path::Path) -> Play {
        let mut p = Play::new_in(doc, root);
        p.s.make_everything(&mut p.world);
        assert_eq!(p.s.unmade(), (0, 0));
        // (Bodies come in as the journal names their things: those lifted onto
        // their floors just now would be before the others.)
        p.s.props.refresh_flags(&mut p.world);
        p
    }

    fn step(&mut self, input: &TickInput, put: Option<[f64; 3]>) {
        if let Some(at) = put {
            self.s.players.body.pos = at.map(|v| v as f32).into();
            self.s.players.body.velocity = Default::default();
        }
        self.s.step(&mut self.world, input);
        self.s.step_monster_ai(&mut self.world);
    }

    fn thing(&self, name: &str) -> usize {
        let names = &self.world.things.names;
        names.iter().position(|n| **n == *name).unwrap()
    }

    fn save(&mut self) -> Map {
        let (full, base, identity) =
            self.s
                .capture_cells(&self.world, "m.json", "2026-12-22T10:00:00");
        doc::bigworld_save(full, &base, identity)
    }

    /// The bodies in the simulation: whose, where, how fast. In the things'
    /// order: a load brings them in as it writes them, and each save here
    /// has other things to write.
    fn bodies(&self) -> Vec<(Handle, [f64; 3], [f64; 3], bool)> {
        let soma = &self.s.props.soma;
        let row = |i: usize| {
            let r = &soma.rows;
            (
                self.s.props.things[i],
                r.position[i],
                r.velocity[i],
                r.awake[i],
            )
        };
        let mut all: Vec<_> = (0..soma.len()).map(row).collect();
        all.sort_by_key(|b| b.0.slot);
        all
    }
}

/// Walking on along the map and back, shooting; `speed` units a second.
fn walk(t: u64, speed: f64) -> (TickInput, Option<[f64; 3]>) {
    let far = LONG - 900.0;
    let gone = t as f64 * speed / 60.0 % (2.0 * far);
    let x = if gone < far { gone } else { 2.0 * far - gone };
    let input = TickInput {
        keys: if t % 80 > 40 { Keys::S } else { Keys::W },
        mouse: (3.0, 0.0),
        shoot: t % 23 == 0,
        use_key: t % 61 == 0,
        ..Default::default()
    };
    (input, (t % 4 == 0).then_some([x, 50.0, 40.0]))
}

/// `a` against `whole`: the players, the bodies in the simulation, and every
/// thing but what `a` has yet to make.
fn same(at: &str, a: &mut Play, whole: &mut Play) {
    same_but(at, a, whole, false);
}

/// [`same`]; with a game `loaded`, whatever the order of the bodies.
fn same_but(at: &str, a: &mut Play, whole: &mut Play, loaded: bool) {
    let body = |p: &Play| {
        let of = p.s.players.iter().map(|p| format!("{:?}", p.body));
        of.collect::<Vec<_>>()
    };
    assert_eq!(body(a), body(whole), "{at}: players");
    assert_eq!(a.bodies(), whole.bodies(), "{at}: bodies");
    let rows = |p: &Play| p.s.props.things.clone();
    assert!(loaded || rows(a) == rows(whole), "{at}: the bodies' order");
    let (x, y) = (&a.world.things, &whole.world.things);
    assert_eq!(x.len(), y.len(), "{at}");
    for r in 0..x.len() {
        let h = x.handle(r);
        let n = &x.names[r];
        assert_eq!(x.tier_of(r), y.tier_of(r), "{at}: {n}");
        assert_eq!(x.is_off(r), y.is_off(r), "{at}: {n}");
        if a.s.props.is_waiting(h) {
            assert!(x.is_parked(r), "{at}: {n} is live and has no body");
            continue;
        }
        assert_eq!(x.pos[r], y.pos[r], "{at}: {n}");
        let same = |k: &str| x.props[r].get(k) == y.props[r].get(k);
        let keys = || x.props[r].keys().chain(y.props[r].keys());
        let own = |k: &str| matches!(k, "id" | "effect_seed");
        let differ: Vec<_> = keys()
            .filter(|k| !same(k) && !own(k))
            .map(|k| (k, x.props[r].get(k), y.props[r].get(k)))
            .collect();
        assert!(differ.is_empty(), "{at}: {n}: {differ:?}");
    }
    let (x, y) = (&a.world.brushes, &whole.world.brushes);
    assert!(x.pos == y.pos && x.records == y.records, "{at}: brushes");
    let sounds = |p: &mut Play| format!("{:?}", p.s.take_sounds());
    assert_eq!(sounds(a), sounds(whole), "{at}: sounds");
}

/// The rest made too, and nothing left to tell them by.
fn same_whole(at: &str, a: &mut Play, whole: &mut Play) {
    a.s.make_everything(&mut a.world);
    assert_eq!(a.s.unmade(), (0, 0));
    same(at, a, whole);
}

#[test]
fn far_things_are_made_once_as_the_player_arrives() {
    let doc = map(true);
    let (mut a, mut b) = (Play::new(&doc), Play::whole(&doc));
    let all = |p: &Play| p.s.props.things.len() + p.s.props.stowed.len() + p.s.unmade().1;
    let bodies = all(&b);
    let (scenery, unmade) = a.s.unmade();
    assert!(
        scenery > 25 && unmade > 35,
        "{scenery} {unmade} of {bodies}"
    );
    // Those that are live, and nothing else.
    assert_eq!(bodies - unmade, a.s.props.things.len());
    assert_eq!(all(&a), bodies);
    let mut last = a.s.unmade();
    let mut most = 0;
    for t in 1..=1500 {
        let (input, put) = walk(t, 700.0);
        a.step(&input, put);
        b.step(&input, put);
        same(&format!("tick {t}"), &mut a, &mut b);
        let now = a.s.unmade();
        assert!(now.0 <= last.0 && now.1 <= last.1, "made again");
        assert_eq!(all(&a), all(&b), "each has one body");
        most = most.max(last.0 - now.0 + last.1 - now.1);
        last = now;
    }
    assert_eq!(last, (0, 0), "all of it has been come by");
    assert!(most <= 16, "{most} made in one tick of a walk");
    same_whole("at the end", &mut a, &mut b);
}

#[test]
fn far_logic_works_from_the_first_tick() {
    let doc = map(true);
    let (mut a, mut b) = (Play::new(&doc), Play::whole(&doc));
    let bomb = a.thing("Bomb");
    let door = |p: &Play| p.s.gameplay.state.movers.doors[0].pos;
    let shut = door(&a);
    let mut moved = false;
    for t in 1..=200 {
        a.step(&TickInput::default(), None);
        b.step(&TickInput::default(), None);
        same(&format!("tick {t}"), &mut a, &mut b);
        assert_eq!(door(&a), door(&b), "tick {t}");
        moved |= door(&a) != shut;
    }
    assert!(moved, "the clock's relay worked the door there");
    assert!(a.s.unmade().1 > 30, "and the rest is not made for it");
    let bomb = a.world.things.handle(bomb);
    assert!(!a.s.props.is_waiting(bomb), "blown up, it had its body");
    // And there it is as it is there.
    for t in 1..=60 {
        let put = (t == 1).then_some([8900.0, 50.0, 0.0]);
        a.step(&TickInput::default(), put);
        b.step(&TickInput::default(), put);
        same(&format!("there, tick {t}"), &mut a, &mut b);
    }
}

#[test]
fn a_teleport_finds_everything_there() {
    let doc = map(true);
    let (mut a, mut b) = (Play::new(&doc), Play::whole(&doc));
    for t in 1..=400u64 {
        let (input, _) = walk(t, 0.0);
        let put = (t % 40 == 0).then(|| [((t * 7919) % 14_000) as f64, 50.0, 40.0]);
        a.step(&input, put);
        b.step(&input, put);
        same(&format!("tick {t}"), &mut a, &mut b);
    }
    same_whole("at the end", &mut a, &mut b);
}

/// The streaming files what moves where it is now: put beside the player, a
/// thing from far away comes in on that tick, and has its body.
#[test]
fn a_far_thing_put_beside_the_player_has_its_body() {
    let doc = map(true);
    let (mut a, mut b) = (Play::new(&doc), Play::whole(&doc));
    for (i, name) in ["Body41_0", "Body38_0", "Body37_1"].iter().enumerate() {
        let r = a.thing(name);
        let h = a.world.things.handle(r);
        assert!(a.s.props.is_waiting(h) && a.world.things.is_parked(r));
        for p in [&mut a, &mut b] {
            let to = [150.0, 40.0, 60.0 * i as f64];
            p.s.place_thing(&mut p.world, h, to);
        }
        for t in 1..=40u64 {
            a.step(&TickInput::default(), None);
            b.step(&TickInput::default(), None);
            assert!(!a.s.props.is_waiting(h) && a.s.props.things.contains(&h));
            same(&format!("{name}, tick {t}"), &mut a, &mut b);
        }
    }
    assert!(a.s.unmade().1 > 30, "and nothing else for it");
    same_whole("at the end", &mut a, &mut b);
}

#[test]
fn the_far_side_of_a_portal_is_made_as_the_player_arrives() {
    let far = 9000.0;
    let more = |to: &str| {
        format!(
            r#","portal_target":"{to}","width":200,"height":256,"rotation":[0,0,0],"active":true,"portal_direction":"both""#
        )
    };
    let (there, back) = (more("Out"), more("In"));
    let doc = map_with(
        true,
        &[
            ("portal", "In", [0.0, 128.0, -100.0], &there),
            ("portal", "Out", [far, 128.0, -100.0], &back),
        ],
    );
    let (mut a, mut b) = (Play::new(&doc), Play::whole(&doc));
    let mut arrived = 0;
    for t in 1..=200u64 {
        for p in [&mut a, &mut b] {
            if arrived == 0 {
                p.s.players.body.angle = (-90.0f64).to_radians();
                p.s.players.body.velocity.z = -300.0;
            }
            p.step(&TickInput::default(), None);
        }
        same(&format!("tick {t}"), &mut a, &mut b);
        let through = a.s.players.body.pos.x > 5000.0;
        assert!(arrived == 0 || through);
        arrived += u32::from(through);
    }
    assert!(arrived > 30, "{:?}", a.s.players.body.pos);
    same_whole("at the end", &mut a, &mut b);
}

#[test]
fn a_cutscene_s_camera_has_the_world_round_it_made() {
    let dir = std::env::temp_dir().join(format!("fio-approach-film-{}", std::process::id()));
    for d in ["cutscenes", "assets/models"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    for model in ["Oil_Drum.obj", "Tree low.obj", "ball.obj"] {
        let file = std::path::Path::new("assets/models").join(model);
        std::fs::copy(root().join(&file), dir.join(&file)).unwrap();
    }
    let key = |t: f64, x: f64| {
        format!(r#"{{"time":{t:?},"pos":[{x:?},100,0],"yaw":0,"pitch":0,"fov":90}}"#)
    };
    let film = format!(
        r#"{{"version":2,"name":"film","actors":[],"camera":[{},{}],"actor_tracks":{{}}}}"#,
        key(0.0, 7000.0),
        key(1.0, 13_000.0)
    );
    std::fs::write(dir.join("cutscenes/film.json"), film).unwrap();
    let film = r#","cutscene_file":"cutscenes/film.json""#;
    let doc = map_with(true, &[("logic_camera", "Cam", [0.0; 3], film)]);
    let (mut a, mut b) = (Play::new_in(&doc, &dir), Play::whole_in(&doc, &dir));
    let before = a.s.unmade();
    for p in [&mut a, &mut b] {
        p.s.fire_input(&mut p.world, "Cam", "Start", "");
        assert!(p.s.cutscene.active());
    }
    for t in 1..=120u64 {
        a.step(&TickInput::default(), None);
        b.step(&TickInput::default(), None);
        same(&format!("tick {t}"), &mut a, &mut b);
        if t == 1 {
            let now = a.s.unmade();
            assert!(now.0 < before.0 && now.1 < before.1, "{before:?} {now:?}");
        }
    }
    assert!(!a.s.cutscene.active());
    let after = a.s.unmade();
    assert!(after.1 < before.1 / 2, "{before:?} {after:?}");
    same_whole("at the end", &mut a, &mut b);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn two_players_each_have_what_is_near_them() {
    let doc = map(true);
    let (mut a, mut b) = (Play::new(&doc), Play::whole(&doc));
    for p in [&mut a, &mut b] {
        p.s.add_player(&p.world).unwrap();
        // (What was made for the one all at once is told of on this tick.)
        p.step(&TickInput::default(), None);
    }
    let alone = a.s.unmade();
    for t in 1..=300u64 {
        let (input, put) = walk(t, 500.0);
        for p in [&mut a, &mut b] {
            let x = 13_000.0 - t as f32 * 8.0;
            p.s.players[1].body.pos = [x, 50.0, 40.0].into();
            p.step(&input, put);
        }
        same(&format!("tick {t}"), &mut a, &mut b);
    }
    assert!(a.s.unmade().1 < alone.1);
    same_whole("at the end", &mut a, &mut b);
}

#[test]
fn a_save_made_and_loaded_far_away_goes_on_the_same() {
    let doc = map(true);
    let (mut a, mut b) = (Play::new(&doc), Play::whole(&doc));
    // (Far enough in that some of what was pushed about is behind.)
    let on = |a: &mut Play, b: &mut Play, from: u64, to: u64| {
        for t in from..=to {
            let (input, put) = walk(t, 900.0);
            a.step(&input, put);
            b.step(&input, put);
            same_but(&format!("tick {t}"), a, b, t > 460);
        }
    };
    on(&mut a, &mut b, 1, 420);
    assert!(a.s.unmade().1 > 10);
    // (Each its own: one never come near is not in the first's.)
    let saves = [a.save(), b.save()];
    on(&mut a, &mut b, 421, 460);
    let load = |p: &mut Play, save: &Map| {
        let plan = doc::plan(save.clone(), None, "m.json", false).expect("accepted");
        p.s.restore_save(&mut p.world, plan);
    };
    load(&mut a, &saves[0]);
    load(&mut b, &saves[1]);
    on(&mut a, &mut b, 461, 560);
    // And over new sessions, which start at the other end.
    let (mut a, mut b) = (Play::new(&doc), Play::whole(&doc));
    load(&mut a, &saves[0]);
    load(&mut b, &saves[1]);
    on(&mut a, &mut b, 461, 700);
    a.s.make_everything(&mut a.world);
    same_but("at the end", &mut a, &mut b, true);
}

#[test]
fn stop_leaves_the_map_as_it_was() {
    let doc = map(true);
    let before = load_world_doc(&doc).unwrap().to_level();
    let mut p = Play::new(&doc);
    for t in 1..=300 {
        let (input, put) = walk(t, 900.0);
        p.step(&input, put);
    }
    assert!(p.s.unmade().1 > 0, "stopped with some of it never made");
    let mut prep = p.s.stop(&mut p.world).unwrap();
    let after = p.world.to_level();
    for key in ["brushes", "things"] {
        let list = |d: &Value| d.get(key).unwrap().as_array().unwrap().clone();
        for (x, y) in list(&after).iter().zip(&list(&before)) {
            assert_eq!(x, y, "Stop put the map back");
        }
    }
    // The next Play starts as the first did.
    let s = PlaySession::start_prepared(&mut p.world, &root(), &mut prep).unwrap();
    let fresh = Play::new(&doc);
    assert_eq!(s.unmade(), fresh.s.unmade());
}

#[test]
fn switching_model_collision_off_and_on_loses_nothing() {
    let doc = map(true);
    let (mut a, mut b) = (Play::new(&doc), Play::whole(&doc));
    for t in 1..=900u64 {
        let (input, put) = walk(t, 900.0);
        if t % 200 == 100 {
            for p in [&mut a, &mut b] {
                p.s.toggle_model_collision(&mut p.world);
            }
        }
        a.step(&input, put);
        b.step(&input, put);
        same(&format!("tick {t}"), &mut a, &mut b);
    }
    same_whole("at the end", &mut a, &mut b);
}

#[test]
fn a_far_thing_that_is_killed_is_never_made() {
    let doc = map(true);
    let (mut a, mut b) = (Play::new(&doc), Play::whole(&doc));
    for p in [&mut a, &mut b] {
        for name in ["Body40_0", "Scenery40", "Body37_0"] {
            p.s.fire_input(&mut p.world, name, "Kill", "");
        }
        p.s.fire_input(&mut p.world, "Body38_0", "Hide", "");
        p.s.fire_input(&mut p.world, "Scenery38", "Hide", "");
    }
    for t in 1..=900u64 {
        let (input, put) = walk(t, 1000.0);
        a.step(&input, put);
        b.step(&input, put);
        same(&format!("tick {t}"), &mut a, &mut b);
    }
    same_whole("at the end", &mut a, &mut b);
}

#[test]
fn it_is_the_same_on_any_number_of_threads() {
    let doc = map(true);
    let run = |threads: usize| {
        fio_par::with_threads(threads, || {
            let mut p = Play::new(&doc);
            let mut seen = Vec::new();
            for t in 1..=600 {
                let (input, put) = walk(t, 1100.0);
                p.step(&input, put);
                seen.push((p.s.unmade(), format!("{:?}", p.bodies())));
            }
            let t = &p.world.things;
            let end: Vec<_> = (0..t.len()).map(|r| (t.pos[r], t.tier_of(r))).collect();
            (seen, end)
        })
    };
    let one = run(1);
    for threads in [2, 4] {
        let other = run(threads);
        for (t, (x, y)) in one.0.iter().zip(&other.0).enumerate() {
            assert_eq!(x, y, "{threads} threads, tick {t}");
        }
        assert_eq!(other.1, one.1, "{threads} threads");
    }
}

#[test]
fn a_map_that_does_not_stream_makes_it_all_at_the_start() {
    let p = Play::new(&map(false));
    assert!(p.s.streaming.is_none());
    assert_eq!(p.s.unmade(), (0, 0));
    assert!(p.s.props.soma.len() > 50);
}

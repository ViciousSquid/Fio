//! A monster's Behaviours (`fio_ai::mindful`, Rust only), each in a small
//! made-up room: the dark, memory, flight, the hunt and skill. And what they
//! cost (`fifty_of_them`, `cargo test --release -- --ignored`).

use fio_ai::state::Phase;
use fio_json::Value;
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::{Handle, World};

/// A walker with its middle at `at`, 96 over the floor.
fn monster(name: &str, at: [i32; 2], more: &str) -> String {
    format!(
        r#"{{"type":"monster","pos":[{},96,{}],"properties":{{"type":"monster","id":"{name}","name":"{name}","health":100,"damage":1,"sprite_width":128,"sprite_height":192,"wake_on_sight":false{more}}}}}"#,
        at[0], at[1]
    )
}

fn lamp(at: [i32; 2]) -> String {
    format!(
        r#"{{"type":"light","pos":[{},200,{}],"properties":{{"type":"light","id":"lamp","name":"lamp","radius":600,"intensity":3}}}}"#,
        at[0], at[1]
    )
}

fn wall(id: &str, at: [i32; 2], size: [i32; 2]) -> String {
    format!(
        r#",{{"pos":[{},256,{}],"size":[{},512,{}],"id":"{id}"}}"#,
        at[0], at[1], size[0], size[1]
    )
}

/// The player at the middle of a floor, who cannot die, in the dark but for
/// the lamps there are.
fn play(things: &[String], walls: &str) -> (World, PlaySession) {
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}}{walls}],"things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"name":"Start","primary":true,"angle":90}}}},{}]}}"#,
        things.join(",")
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    s.players.vitals.health = 1e6;
    (w, s)
}

fn run(s: &mut PlaySession, w: &mut World, seconds: f64) {
    for _ in 0..(seconds / fio_sim::session::TICK_DT) as usize {
        s.step(w, &TickInput::default());
        s.step_monster_ai(w);
    }
}

/// The first shot (of 50 damage) that meets the player in so many seconds, and
/// how many do. (What is over 100 health runs out by itself, 1 a second.)
fn shots(s: &mut PlaySession, w: &mut World, seconds: f64) -> (Option<f64>, usize) {
    let (mut first, mut met) = (None, 0);
    for i in 0..(seconds * 10.0) as usize {
        let had = s.players.vitals.health;
        run(s, w, 0.1);
        if had - s.players.vitals.health > 25.0 {
            first = first.or(Some(i as f64 * 0.1));
            met += 1;
        }
    }
    (first, met)
}

/// Until `is`, and how long that took.
fn until(
    s: &mut PlaySession,
    w: &mut World,
    most: f64,
    is: impl Fn(&PlaySession, &World) -> bool,
) -> Option<f64> {
    let mut t = 0.0;
    while t < most {
        if is(s, w) {
            return Some(t);
        }
        run(s, w, 0.1);
        t += 0.1;
    }
    None
}

fn at(w: &World, name: &str) -> Handle {
    let t = &w.things;
    let row = (0..t.len()).find(|&r| t.props[r].get("name").and_then(Value::as_str) == Some(name));
    t.handle(row.expect(name))
}
fn place(w: &World, name: &str) -> [f64; 3] {
    w.things.pos[w.things.row(at(w, name)).unwrap()].to_array()
}
fn far(a: [f64; 3], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[2] - b[1])
}
fn sees(s: &PlaySession, w: &World, name: &str) -> bool {
    let st = s.monsters.ai.states.get(&at(w, name));
    st.is_some_and(|st| st.in_sight)
}
fn phase(s: &PlaySession, w: &World, name: &str) -> Option<Phase> {
    let st = s.monsters.ai.states.get(&at(w, name))?;
    st.investigation.as_ref().map(|i| i.phase)
}
fn player_to(s: &mut PlaySession, to: [f32; 2]) {
    let y = s.players.body.pos.y;
    s.players.body.pos = fio_math::Vec3::new(to[0], y, to[1]);
}

#[test]
fn in_the_dark_it_makes_nobody_out_until_they_are_near() {
    let dark = r#","fooled_by_dark":true"#;
    for (more, lit, seen) in [("", false, true), (dark, true, true), (dark, false, false)] {
        let mut things = vec![monster("M", [600, 0], more)];
        things.extend(lit.then(|| lamp([0, 0])));
        let (mut w, mut s) = play(&things, "");
        run(&mut s, &mut w, 0.5);
        assert_eq!(sees(&s, &w, "M"), seen, "{more} {lit}");
        if !seen {
            assert_eq!(s.players.vitals.health, 1e6);
            // Near enough it does.
            player_to(&mut s, [450.0, 0.0]);
            run(&mut s, &mut w, 0.5);
            assert!(sees(&s, &w, "M"));
        }
    }
}

/// One asleep in the dark wakes for whom it makes out, not before; and goes
/// on looking for as long as somebody is about.
#[test]
fn it_sleeps_on_in_the_dark_until_the_light_goes_on() {
    let more = r#","fooled_by_dark":true"#;
    let sleeper =
        monster("M", [600, 0], more).replace("\"wake_on_sight\":false", "\"wake_on_sight\":true");
    let off = lamp([0, 0]).replace("\"radius\"", "\"state\":false,\"radius\"");
    let (mut w, mut s) = play(&[sleeper, off], "");
    let awake = |w: &World| {
        let r = w.things.row(at(w, "M")).unwrap();
        w.things.props[r].get("awake").is_some_and(Value::truthy)
    };
    run(&mut s, &mut w, 2.0);
    assert!(!awake(&w));
    s.fire_input(&mut w, "lamp", "TurnOn", "");
    run(&mut s, &mut w, 0.5);
    assert!(awake(&w));
}

/// Round the corner of a wall the player goes out of its sight: as ever a
/// monster knows where they are (it is near); one that remembers goes to
/// where they were, and what it knew fades.
#[test]
fn it_goes_where_it_last_saw_them() {
    let walls = wall("wall", [300, 700], [16, 1200]);
    let (mut w, mut s) = play(&[monster("M", [700, 0], r#","remembers":true"#)], &walls);
    run(&mut s, &mut w, 0.5);
    assert!(sees(&s, &w, "M"));
    player_to(&mut s, [150.0, 700.0]); // behind the wall
    run(&mut s, &mut w, 1.0);
    assert!(!sees(&s, &w, "M"));
    assert_eq!(phase(&s, &w, "M"), Some(Phase::Investigate));
    let arrives = |s: &PlaySession, w: &World| phase(s, w, "M") == Some(Phase::Look);
    // (Not all the way: from the corner on it would see them.)
    player_to(&mut s, [150.0, 3000.0]);
    assert!(until(&mut s, &mut w, 15.0, arrives).is_some());
    assert!(
        far(place(&w, "M"), [0.0, 0.0]) < 80.0,
        "{:?}",
        place(&w, "M")
    );
    // Then it lets it be, and goes home.
    let home = |_: &PlaySession, w: &World| far(place(w, "M"), [700.0, 0.0]) < 80.0;
    assert!(until(&mut s, &mut w, 30.0, home).is_some());
    // Without: it is after them through the wall.
    let (mut w, mut s) = play(&[monster("M", [700, 0], "")], &walls);
    player_to(&mut s, [150.0, 700.0]);
    run(&mut s, &mut w, 1.0);
    assert!(sees(&s, &w, "M"));
}

/// The same of another monster it fights.
#[test]
fn it_remembers_monsters_too() {
    let things = [
        monster("M", [700, 0], r#","remembers":true,"team":"red""#),
        monster(
            "Foe",
            [0, 2000],
            r#","non_hostile":true,"team":"blue","health":9999"#,
        ),
    ];
    let (mut w, mut s) = play(&things, &wall("wall", [300, 2700], [16, 1200]));
    player_to(&mut s, [-3500.0, -3500.0]);
    w.set_thing_pos(at(&w, "M"), fio_math::DVec3::new(700.0, 96.0, 2000.0));
    run(&mut s, &mut w, 0.5);
    assert!(sees(&s, &w, "M"));
    w.set_thing_pos(at(&w, "Foe"), fio_math::DVec3::new(150.0, 96.0, 3500.0));
    let comes = |_: &PlaySession, w: &World| far(place(w, "M"), [0.0, 2000.0]) < 80.0;
    assert!(
        until(&mut s, &mut w, 15.0, comes).is_some(),
        "{:?}",
        place(&w, "M")
    );
}

/// Weak, it runs behind the wall next to it, gets its breath back and is in
/// the fight again; with health to be had it runs for that.
#[test]
fn it_gets_out_of_a_fight_it_is_losing_and_comes_back() {
    let walls = wall("wall", [600, 400], [16, 400]);
    let more = r#","flees":true"#;
    let it = monster("M", [500, 100], more).replace("\"damage\":1,", "\"damage\":50,");
    let (mut w, mut s) = play(&[it], &walls);
    run(&mut s, &mut w, 1.0);
    let hidden = |s: &PlaySession, w: &World| {
        let [x, y, z] = place(w, "M").map(|v| v as f32);
        let eye = fio_math::Vec3::new(0.0, 60.0, 0.0);
        !(s.grid).has_line_of_sight(eye, fio_math::Vec3::new(x, y, z), true)
    };
    assert!(!hidden(&s, &w));
    s.fire_input(&mut w, "M", "SetHealth", "30");
    assert!(
        until(&mut s, &mut w, 8.0, hidden).is_some(),
        "{:?}",
        place(&w, "M")
    );
    assert_eq!(shots(&mut s, &mut w, 1.0).1, 0, "it lies low");
    assert!(shots(&mut s, &mut w, 20.0).1 > 0, "it comes back");
}

#[test]
fn it_runs_for_health_if_it_takes_it() {
    let kit = r#"{"type":"prop_physics","pos":[900,16,300],"properties":{"id":"K","name":"K","render_mode":"billboard","physics_enabled":false,"collect_enabled":true,"collect_activation":"walk_over","collect_type":"health","collect_value":60}}"#;
    for (more, want) in [(r#","takes_health":true"#, 90), ("", 30)] {
        let more = format!(r#","flees":true{more}"#);
        let (mut w, mut s) = play(&[monster("M", [600, 0], &more), kit.into()], "");
        run(&mut s, &mut w, 0.5);
        s.fire_input(&mut w, "M", "SetHealth", "30");
        run(&mut s, &mut w, 6.0);
        let r = w.things.row(at(&w, "M")).unwrap();
        let health = w.things.props[r].get("health").and_then(Value::as_f64);
        assert_eq!(health, Some(f64::from(want)));
    }
}

/// The player slips into the one side room there is: a hunter looks where
/// they were, and then in there; another one goes home.
#[test]
fn it_searches_where_they_may_have_gone() {
    // A hall along x, with a room off it at x = 0, z from 300 to 900.
    let walls = [
        wall("near", [0, -300], [3000, 16]),
        wall("left", [-900, 300], [1500, 16]),
        wall("right", [900, 300], [1500, 16]),
        wall("room l", [-400, 700], [16, 800]),
        wall("room r", [400, 700], [16, 800]),
        wall("room end", [0, 1100], [800, 16]),
    ]
    .concat();
    for (more, finds) in [(r#","hunts":true"#, true), ("", false)] {
        let more = format!(r#","remembers":true{more}"#);
        let (mut w, mut s) = play(&[monster("M", [900, 0], &more)], &walls);
        player_to(&mut s, [250.0, 0.0]);
        run(&mut s, &mut w, 0.5);
        assert!(sees(&s, &w, "M"));
        player_to(&mut s, [330.0, 1000.0]);
        run(&mut s, &mut w, 1.0);
        assert!(!sees(&s, &w, "M"));
        let found = until(&mut s, &mut w, 40.0, |s, w| sees(s, w, "M"));
        assert_eq!(found.is_some(), finds, "{more}: {:?}", place(&w, "M"));
        if !finds {
            assert!(far(place(&w, "M"), [900.0, 0.0]) < 80.0, "home");
        }
    }
}

/// Seconds until its first shot, and shots that met in a minute.
fn shoots(skill: &str) -> (f64, usize) {
    let it = monster("M", [500, 0], skill).replace("\"damage\":1,", "\"damage\":50,");
    let (mut w, mut s) = play(&[it], "");
    let (first, met) = shots(&mut s, &mut w, 60.0);
    (first.unwrap(), met)
}

#[test]
fn skill_is_how_soon_it_shoots_and_how_often_it_meets() {
    let [none, best, fair, poor] = ["", "100", "50", "0"].map(|n| {
        shoots(&match n {
            "" => String::new(),
            n => format!(r#","ai_skill":{n}"#),
        })
    });
    println!("{none:?} {best:?} {fair:?} {poor:?}");
    assert_eq!(none, best);
    assert!(none.1 > fair.1 && fair.1 > poor.1 && poor.1 > 0);
    assert!(poor.0 > none.0 + 0.7, "it takes its time");
    assert!((poor.1 as f64) < 0.55 * none.1 as f64);
}

/// The same twice; and a game saved in the middle of it goes on alike.
#[test]
fn it_is_the_same_every_time() {
    let more = r#","fooled_by_dark":true,"remembers":true,"flees":true,"hunts":true,"ai_skill":40"#;
    let walls = wall("wall", [300, 700], [16, 1200]);
    let go = || {
        let things = [
            monster("M", [700, 0], more),
            monster("N", [600, 200], more),
            lamp([0, 0]),
        ];
        let (mut w, mut s) = play(&things, &walls);
        run(&mut s, &mut w, 2.0);
        s.fire_input(&mut w, "M", "SetHealth", "20");
        player_to(&mut s, [150.0, 700.0]);
        run(&mut s, &mut w, 9.0);
        let said = |n: &str| {
            let st = &s.monsters.ai.states[&at(&w, n)];
            (place(&w, n), format!("{:?}", st.to_map()))
        };
        [said("M"), said("N")]
    };
    assert_eq!(go(), go());
    let st = |text: &str| fio_json::parse(text).unwrap();
    for (_, map) in go() {
        assert!(map.contains("mind"), "{map}");
    }
    let mind = st(
        r#"{"mind":{"sees":true,"unseen":true,"looks_at":7,"last":[1.0,2.0,3.0],"last_tick":5,"going":[0.5,0.0,0.0],"spots":[[1.0,2.0,3.0],[4.0,5.0,6.0]],"been":[9,0],"goes":1,"goes_since":3,"search_ends":99,"flight":{"to":[1.0,1.0,1.0],"then":[2.0,1.0,1.0],"stuck":0.25,"until":50,"rests":false,"best":12.5},"stands_until":70,"clear_since":4,"aims":33.5}}"#,
    );
    let read = |m: &Value| fio_ai::state::MonsterState::from_map(m.as_object().unwrap(), Some);
    let once = read(&mind);
    assert!(once
        .mind
        .as_ref()
        .is_some_and(|m| m.flight.is_some() && m.goes == Some((1, 3))));
    assert_eq!(read(&Value::Object(once.to_map())).mind, once.mind);
}

/// Two sides fight in a hall with a lamp or two; saved at any time of it and
/// loaded, each goes on after the one it was after, and looks round again when
/// it would have.
#[test]
fn a_fight_goes_on_alike_after_a_load() {
    let all =
        r#","fooled_by_dark":true,"remembers":true,"hunts":true,"ai_skill":70,"uses_weapons":true"#;
    let things = || {
        let mut things: Vec<String> = (0..8)
            .map(|i| {
                let (side, z) = (i % 2, i / 2 * 260 - 390);
                let more = format!(
                    r#"{all},"team":"{}","health":4000"#,
                    ["one", "two"][side as usize]
                );
                monster(&format!("m{i}"), [side * 900 - 450, z], &more)
            })
            .collect();
        things.extend(
            [[-300, -200], [250, 300]]
                .into_iter()
                .enumerate()
                .map(|(i, at)| lamp(at).replace("lamp", &format!("lamp{i}"))),
        );
        things
    };
    let walls = wall("w1", [0, 0], [16, 300]) + &wall("w2", [200, -500], [300, 16]);
    let now = |s: &PlaySession, w: &World| -> Vec<String> {
        let t = &w.things;
        let one = |i: usize| {
            let h = at(w, &format!("m{i}"));
            let foe = s.monsters.ai.states[&h].mind.as_ref().and_then(|m| m.foe);
            let foe = foe.and_then(|f| t.row(f)).map(|r| t.ids[r].to_string());
            format!(
                "{:?} {foe:?} {:?}",
                place(w, &format!("m{i}")),
                s.monsters.ai.states[&h].to_map()
            )
        };
        (0..8).map(one).collect()
    };
    let (mut w, mut s) = play(&things(), &walls);
    s.players.vitals.god_mode = true;
    player_to(&mut s, [3000.0, 3000.0]);
    let (mut saves, mut after) = (Vec::new(), 0);
    for tick in 0..900 {
        s.step(&mut w, &TickInput::default());
        s.step_monster_ai(&mut w);
        if tick > 120 && tick % 37 == 0 {
            // As it is in a file.
            let save = Value::from(s.capture_save(&w, "maps/x.json", "now"));
            let save = fio_json::parse(&fio_json::dumps_compact(&save)).unwrap();
            saves.push((tick, save.as_object().unwrap().clone()));
            after += now(&s, &w)
                .iter()
                .filter(|m| m.contains("Some(\"m"))
                .count();
        }
    }
    assert!(after > 20, "they fight: {after}");
    let end = now(&s, &w);
    for (tick, save) in saves {
        let (mut w, mut s) = play(&things(), &walls);
        let save = fio_format::savegame::plan(save, None, "maps/x.json", true).unwrap();
        s.restore_save(&mut w, save);
        for _ in tick + 1..900 {
            s.step(&mut w, &TickInput::default());
            s.step_monster_ai(&mut w);
        }
        assert_eq!(now(&s, &w), end, "saved after {tick}");
    }
}

/// Milliseconds of a second's AI steps, of 50 monsters in a hall with pillars
/// and lamps, the player going round it.
#[test]
#[ignore = "a measurement"]
fn fifty_of_them() {
    let all = r#","fooled_by_dark":true,"remembers":true,"flees":true,"hunts":true,"ai_skill":60"#;
    let mut walls = String::new();
    for i in 0..36 {
        walls += &wall(
            &format!("p{i}"),
            [(i % 6) * 400 - 1000, (i / 6) * 400 - 1000],
            [64, 64],
        );
    }
    let ways = [
        ("none on", ""),
        ("on its own", r#","leads":1"#),
        ("the dark", r#","fooled_by_dark":true"#),
        ("memory", r#","remembers":true"#),
        ("flight", r#","flees":true"#),
        ("the hunt", r#","hunts":true"#),
        ("ai_skill", r#","ai_skill":60"#),
        ("all", all),
    ];
    for (name, more) in ways {
        let mut things: Vec<String> = (0..50)
            .map(|i| {
                monster(
                    &format!("m{i}"),
                    [(i % 10) * 240 - 1100, (i / 10) * 500 - 1200],
                    more,
                )
            })
            .collect();
        things.extend((0..40).map(|i| {
            lamp([(i % 8) * 600 - 2100, (i / 8) * 600 - 1200]).replace("lamp", &format!("lamp{i}"))
        }));
        let (mut w, mut s) = play(&things, &walls);
        let mut spent = Vec::new();
        for t in 0..1800 {
            let a = t as f32 / 200.0;
            player_to(&mut s, [a.cos() * 900.0, a.sin() * 900.0]);
            s.step(&mut w, &TickInput::default());
            let from = std::time::Instant::now();
            s.step_monster_ai(&mut w);
            spent.push(from.elapsed().as_secs_f64() * 1e3);
        }
        let sum: f64 = spent.iter().sum();
        spent.sort_by(f64::total_cmp);
        println!(
            "50 monsters, {name}: {:.3} ms a step, 99 of 100 under {:.3}, the longest {:.3}",
            sum / 900.0,
            spent[spent.len() * 99 / 100],
            spent.last().unwrap()
        );
    }
}

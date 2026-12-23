//! Monsters on the map's terrain, and a monster walked by a game's code
//! (Rust only): small made terrains, by both of the AI's paths.

use fio_json::Value;
use fio_physics::Terrain;
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::{Handle, World};

/// Half the monsters' height.
const HALF: f64 = 64.0;
const CELL: i32 = 32;

/// A terrain 4096 across, as high at `(x, z)` as `height` says.
fn terrain(height: impl Fn(f64, f64) -> f64, more: &str) -> String {
    let n = 2048 / CELL;
    let mut cells = Vec::new();
    for gx in -n..=n {
        for gz in -n..=n {
            let h = height((gx * CELL) as f64, (gz * CELL) as f64);
            if h != 0.0 {
                cells.push(format!("[{gx},{gz},{h:?}]"));
            }
        }
    }
    format!(
        r#""terrain_data":{{"enabled":true,"solid":true,"chunk_size":1024,"mesh_scale":1,"min_chunk_x":-2,"max_chunk_x":1,"min_chunk_z":-2,"max_chunk_z":1,"sculpt_grid_resolution":{CELL},"custom_biome":{{"base_height":0,"height_scale":0,"mountains_enabled":false,"valleys_enabled":false,"plateaus_enabled":false}},"sculpt_offsets":[{}]{more}}}"#,
        cells.join(",")
    )
}

fn monster(name: &str, at: [f64; 3], more: &str) -> String {
    format!(
        r#"{{"type":"monster","pos":{at:?},"properties":{{"id":"{name}","name":"{name}","health":100,"damage":0,"sprite_width":128,"sprite_height":128{more}}}}}"#
    )
}

/// The player at `(x, z)`, out of all harm.
fn play(ground: &str, player: [f64; 3], brushes: &str, things: &[String]) -> (World, PlaySession) {
    let comma = if ground.is_empty() { "" } else { "," };
    let doc = format!(
        r#"{{"version":5{comma}{ground},"brushes":[{brushes}],"things":[{{"type":"playerstart","pos":{player:?},"properties":{{"name":"Start","primary":true,"angle":90}}}},{}]}}"#,
        things.join(",")
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    s.players.vitals.god_mode = true;
    (w, s)
}

fn tick(s: &mut PlaySession, w: &mut World) {
    s.step(w, &TickInput::default());
    s.step_monster_ai(w);
}
fn run(s: &mut PlaySession, w: &mut World, ticks: usize) {
    (0..ticks).for_each(|_| tick(s, w));
}
fn at(w: &World, name: &str) -> Handle {
    let t = &w.things;
    let row = (0..t.len()).find(|&r| t.props[r].get("name").and_then(Value::as_str) == Some(name));
    t.handle(row.expect(name))
}
fn pos(w: &World, name: &str) -> [f64; 3] {
    w.things.pos[w.things.row(at(w, name)).unwrap()].to_array()
}
fn angle(w: &World, name: &str) -> f64 {
    let r = w.things.row(at(w, name)).unwrap();
    fio_ai::props::get_f64_or(&w.things.props[r], "angle", 0.0)
}
/// How far its feet are over the terrain.
fn over(s: &PlaySession, w: &World, name: &str) -> f64 {
    let p = pos(w, name);
    p[1] - HALF - s.terrain.as_ref().unwrap().height_at(p[0], p[2]).unwrap()
}

/// Up at `slope` from x = 100, 300 across, and down again.
fn ridge(slope: f64) -> impl Fn(f64, f64) -> f64 {
    move |x, _| (320.0 - (x - 448.0).abs()).max(0.0) * slope
}
/// The AI's own path for one monster (the dense pass leaves it out).
const SINGLE: &str = r#","seeks_pickups":true"#;
const ASLEEP: &str = r#","triggered":true"#;
const AWAKE: &str = r#","wake_on_sight":false"#;

#[test]
fn sleepers_settle_and_the_rest_fall() {
    let ground = terrain(|x, _| x * 0.25, "");
    let (mut w, mut s) = play(
        &ground,
        [-1500.0, 0.0, 0.0],
        "",
        &[
            monster("sunk", [400.0, 100.0, 0.0], ASLEEP),
            monster("deep", [400.0, -200.0, 300.0], ASLEEP),
            monster("above", [400.0, 200.0, 600.0], ASLEEP),
            monster("high", [400.0, 700.0, 900.0], ASLEEP),
            monster("falls", [800.0, 700.0, 0.0], AWAKE),
            monster("falls1", [800.0, 700.0, 300.0], &format!("{AWAKE}{SINGLE}")),
            monster("flyer", [800.0, 0.0, 600.0], &format!(r#"{ASLEEP},"monster_type":"flying""#)),
        ],
    );
    run(&mut s, &mut w, 3);
    for name in ["sunk", "deep", "above", "flyer"] {
        assert!(over(&s, &w, name).abs() < 1e-6, "{name}");
    }
    assert_eq!(pos(&w, "high")[1], 700.0);
    assert!(over(&s, &w, "falls") > 100.0);
    run(&mut s, &mut w, 200);
    assert!(over(&s, &w, "falls").abs() < 0.1 && over(&s, &w, "falls1").abs() < 0.1);
    // Stop puts them back where the map has them.
    s.stop(&mut w);
    assert_eq!(pos(&w, "sunk"), [400.0, 100.0, 0.0]);
}

/// The whole way of a chaser from beyond a ridge, by both paths: the same,
/// and on the ground all along.
#[test]
fn a_chase_goes_over_a_hill_the_same_by_both_paths() {
    let mut ways = Vec::new();
    for more in ["", SINGLE] {
        let (mut w, mut s) = play(
            &terrain(ridge(0.8), ""),
            [-80.0, 40.0, 0.0],
            "",
            &[monster("m", [900.0, 64.0, 20.0], &format!("{AWAKE}{more}"))],
        );
        let mut way = Vec::new();
        let mut top = 0.0f64;
        for i in 0..900 {
            tick(&mut s, &mut w);
            if i > 4 {
                assert!(over(&s, &w, "m").abs() < 0.2, "tick {i}: {}", over(&s, &w, "m"));
            }
            top = top.max(pos(&w, "m")[1]);
            way.push(pos(&w, "m"));
        }
        assert!(top > 64.0 + 240.0, "over the ridge: {top}");
        assert!(pos(&w, "m")[0] < 100.0, "{:?}", pos(&w, "m"));
        ways.push(way);
    }
    assert_eq!(ways[0], ways[1]);
}

#[test]
fn a_hillside_too_steep_stops_them() {
    for more in ["", SINGLE] {
        // The same height, reached at 60 degrees.
        let (mut w, mut s) = play(
            &terrain(ridge(1.75), ""),
            [-80.0, 40.0, 0.0],
            "",
            &[monster("m", [900.0, 64.0, 20.0], &format!("{AWAKE}{more}"))],
        );
        for _ in 0..600 {
            tick(&mut s, &mut w);
            assert!(pos(&w, "m")[0] > 700.0 && pos(&w, "m")[1] < 64.0 + 60.0, "{:?}", pos(&w, "m"));
            assert!(over(&s, &w, "m") > -0.2);
        }
        assert!(pos(&w, "m")[0] < 780.0, "it came as far as the foot: {:?}", pos(&w, "m"));
    }
}

#[test]
fn a_brush_over_the_terrain_wins_where_it_is_higher() {
    // A floor through a hillside: its top at 100, the hill higher from 400.
    let floor = r#"{"pos":[0,92,0],"size":[2000,16,1200],"id":"floor"}"#;
    for more in ["", SINGLE] {
        let (mut w, mut s) = play(
            &terrain(|x, _| x.max(0.0) * 0.25, ""),
            [-80.0, 140.0, 0.0],
            floor,
            &[
                monster("stands", [200.0, 180.0, 300.0], &format!(r#"{AWAKE},"non_hostile":true{more}"#)),
                monster("comes", [900.0, 300.0, 0.0], &format!("{AWAKE}{more}")),
            ],
        );
        run(&mut s, &mut w, 60);
        assert!((pos(&w, "stands")[1] - 164.0).abs() <= 1.0);
        assert!(over(&s, &w, "comes").abs() < 0.2);
        run(&mut s, &mut w, 700);
        let p = pos(&w, "comes");
        assert!(p[0] < 300.0 && (p[1] - 164.0).abs() <= 1.0, "{p:?}");
    }
}

#[test]
fn a_patrol_walks_over_a_hill_and_back() {
    let node = |name: &str, x: f64, next: &str| {
        format!(r#"{{"type":"path_node","pos":[{x},64,0],"properties":{{"id":"{name}","name":"{name}","radius":32,"next_node":"{next}"}}}}"#)
    };
    let patrol = r#","wake_on_sight":false,"patrol":true,"patrol_target":"A""#;
    let (mut w, mut s) = play(
        &terrain(ridge(0.6), ""),
        [-1500.0, 40.0, -1900.0],
        "",
        &[monster("m", [-100.0, 64.0, 0.0], patrol), node("A", 900.0, "B"), node("B", -100.0, "A")],
    );
    s.players.vitals.notarget = true;
    let (mut far, mut top, mut back) = (0.0f64, 0.0f64, false);
    for i in 0..2000 {
        tick(&mut s, &mut w);
        if i > 4 {
            assert!(over(&s, &w, "m").abs() < 0.2, "{}", over(&s, &w, "m"));
        }
        far = far.max(pos(&w, "m")[0]);
        top = top.max(pos(&w, "m")[1]);
        back |= far > 860.0 && pos(&w, "m")[0] < 0.0;
    }
    assert!(far > 860.0 && top > 64.0 + 180.0, "{far} {top}");
    assert!(back, "and back");
    // And sent, as the console's walkto sends it.
    let h = at(&w, "m");
    w.set_thing_property(h, "patrol", Value::Bool(false));
    w.set_thing_property(h, "walk_to", Value::Str("900 0 500".into()));
    run(&mut s, &mut w, 900);
    let p = pos(&w, "m");
    assert!((p[0] - 900.0).abs() < 40.0 && (p[2] - 500.0).abs() < 40.0, "{p:?}");
    assert!(over(&s, &w, "m").abs() < 0.2);
}

#[test]
fn knocked_up_a_hill_and_dead_on_it() {
    let steep = |x: f64, _: f64| (x - 640.0).max(0.0) * 1.75;
    let (mut w, mut s) = play(
        &terrain(|x, z| if z > 500.0 { steep(x, z) } else { x.max(0.0) * 0.5 }, ""),
        [-1500.0, 40.0, 0.0],
        "",
        &[
            monster("m", [200.0, 164.0, 0.0], ASLEEP),
            monster("wall", [600.0, 64.0, 1000.0], ASLEEP),
            monster("body", [400.0, 700.0, -600.0], r#","dead":true"#),
        ],
    );
    run(&mut s, &mut w, 2);
    let (m, wall, body) = (at(&w, "m"), at(&w, "wall"), at(&w, "body"));
    s.monsters.ai.knock_back(m, 1.0, 0.0, 600.0);
    s.monsters.ai.knock_back(wall, 1.0, 0.0, 600.0);
    w.set_thing_property(body, "dead", Value::Bool(true));
    for _ in 0..240 {
        tick(&mut s, &mut w);
        assert!(over(&s, &w, "m").abs() < 1.0 && over(&s, &w, "wall").abs() < 1.0);
    }
    assert!(pos(&w, "m")[0] > 260.0);
    let x = pos(&w, "wall")[0];
    assert!((620.0..660.0).contains(&x), "{x}");
    assert!(over(&s, &w, "body").abs() < 1.0, "{}", over(&s, &w, "body"));
}

#[test]
fn a_hole_cut_in_the_terrain_is_a_hole() {
    let cut = r#","csg_subtractions":[[100,-300,-2000,500,100,2000]]"#;
    let (mut w, mut s) = play(
        &terrain(|_, _| 0.0, cut),
        [-80.0, 40.0, 0.0],
        "",
        &[monster("m", [900.0, 64.0, 0.0], AWAKE)],
    );
    run(&mut s, &mut w, 900);
    let p = pos(&w, "m");
    assert!((p[1] - (HALF - 300.0)).abs() < 0.2 && p[0] > 100.0 && p[0] < 110.0, "{p:?}");
}

#[test]
fn walked_by_a_game_at_the_speed_it_says() {
    for (more, single) in [(AWAKE, false), (ASLEEP, false), (r#","disabled":true"#, false), (AWAKE, true)] {
        let extra = if single { SINGLE } else { "" };
        let (mut w, mut s) = play(
            &terrain(|x, _| x.max(0.0) * 0.5, ""),
            [-800.0, 40.0, 0.0],
            "",
            &[monster("m", [0.0, 64.0, 0.0], &format!("{more}{extra}"))],
        );
        let m = at(&w, "m");
        // Not a whole number of the AI's passes, begun on either tick.
        run(&mut s, &mut w, 3 + usize::from(single));
        let from = pos(&w, "m");
        let ticks = 61;
        for _ in 0..ticks {
            s.step(&mut w, &TickInput::default());
            assert!(s.walk_thing(&mut w, m, 3.0, 4.0, 100.0));
            assert!(s.walk_thing(&mut w, m, 3.0, 4.0, 100.0), "again: nothing more");
            s.step_monster_ai(&mut w);
            assert!(over(&s, &w, "m").abs() < 0.2, "{}", over(&s, &w, "m"));
        }
        let to = pos(&w, "m");
        let secs = ticks as f64 * fio_sim::TICK_DT;
        let (dx, dz) = (to[0] - from[0], to[2] - from[2]);
        assert!((dx - 60.0 * secs).abs() < 0.05 && (dz - 80.0 * secs).abs() < 0.05, "{more}: {dx} {dz} in {secs}");
        assert!((angle(&w, "m") - 36.8699).abs() < 0.01);
        // Let go, one that hunts the player goes its own way again.
        run(&mut s, &mut w, 60);
        assert_eq!(pos(&w, "m")[0] < to[0] - 20.0, more == AWAKE, "{more}");
        s.stop(&mut w);
        assert_eq!(pos(&w, "m"), [0.0, 64.0, 0.0]);
    }
}

#[test]
fn walked_into_a_wall_off_a_ledge_and_not_at_all() {
    // No terrain: a floor, a wall, and a ledge at z = 1000.
    let brushes = r#"{"pos":[0,-8,0],"size":[4000,16,2000],"id":"floor"},{"pos":[600,128,0],"size":[16,256,2000],"id":"wall"},{"pos":[0,-308,0],"size":[4000,16,8000],"id":"low"}"#;
    let (mut w, mut s) = play(
        "",
        [-1500.0, 40.0, 0.0],
        brushes,
        &[
            monster("m", [300.0, 64.0, 0.0], r#","disabled":true"#),
            monster("edge", [0.0, 64.0, 900.0], ASLEEP),
            monster("gone", [0.0, 64.0, -500.0], r#","hidden":true"#),
        ],
    );
    let (m, edge, gone) = (at(&w, "m"), at(&w, "edge"), at(&w, "gone"));
    run(&mut s, &mut w, 2);
    for _ in 0..240 {
        s.step(&mut w, &TickInput::default());
        assert!(s.walk_thing(&mut w, m, 1.0, 0.2, 200.0));
        assert!(s.walk_thing(&mut w, edge, 0.0, 1.0, 150.0));
        assert!(!s.walk_thing(&mut w, gone, 0.0, 1.0, 150.0));
        assert!(!s.walk_thing(&mut w, m, f64::NAN, 1.0, 150.0));
        s.step_monster_ai(&mut w);
    }
    let p = pos(&w, "m");
    assert!(p[0] < 492.1 && p[0] > 480.0 && p[2] > 100.0, "slid along the wall: {p:?}");
    let p = pos(&w, "edge");
    assert!(p[2] > 1300.0 && (p[1] - (HALF - 300.0)).abs() <= 1.0, "fell: {p:?}");
    let start = w.things.handle(0);
    assert!(!s.walk_thing(&mut w, start, 1.0, 0.0, 100.0), "no monster");
    w.set_thing_property(m, "dead", Value::Bool(true));
    assert!(!s.walk_thing(&mut w, m, 1.0, 0.0, 100.0), "dead");
}

#[test]
fn a_game_cannot_walk_one_up_too_steep_a_hill() {
    for (slope, climbs) in [(0.9, true), (1.75, false)] {
        for more in [ASLEEP, r#","disabled":true"#] {
            let (mut w, mut s) =
                play(&terrain(ridge(slope), ""), [-1500.0, 40.0, 0.0], "", &[monster("m", [0.0, 64.0, 0.0], more)]);
            let m = at(&w, "m");
            for _ in 0..240 {
                s.step(&mut w, &TickInput::default());
                assert!(s.walk_thing(&mut w, m, 1.0, 0.0, 150.0));
                s.step_monster_ai(&mut w);
                assert!(over(&s, &w, "m").abs() < 0.2);
            }
            let p = pos(&w, "m");
            assert_eq!(p[0] > 590.0, climbs, "{slope}: {p:?}");
            assert!(climbs || (p[0] > 100.0 && p[0] < 180.0), "{slope}: {p:?}");
        }
    }
}

/// The dense pass's own patrols: the player seen by nobody, but there.
#[test]
fn friendly_patrols_cross_a_hill_by_the_dense_path() {
    let node = |name: &str, x: f64, next: &str| {
        format!(r#"{{"type":"path_node","pos":[{x},64,0],"properties":{{"id":"{name}","name":"{name}","radius":32,"next_node":"{next}"}}}}"#)
    };
    let patrol = r#","wake_on_sight":false,"non_hostile":true,"patrol":true,"patrol_target":"A""#;
    let (mut w, mut s) = play(
        &terrain(ridge(0.6), ""),
        [-1500.0, 40.0, -1900.0],
        "",
        &[monster("m", [-100.0, 64.0, 0.0], patrol), node("A", 900.0, "B"), node("B", -100.0, "A")],
    );
    let (mut far, mut top) = (0.0f64, 0.0f64);
    for i in 0..1200 {
        tick(&mut s, &mut w);
        assert!(i <= 4 || over(&s, &w, "m").abs() < 0.2, "{}", over(&s, &w, "m"));
        far = far.max(pos(&w, "m")[0]);
        top = top.max(pos(&w, "m")[1]);
    }
    assert!(far > 860.0 && top > 64.0 + 180.0, "{far} {top}");
}

/// A weak pull down, the monster upright: the terrain holds it, and a game
/// walks it over the hill at the speed it says.
#[test]
fn under_a_gravity_volume_the_terrain_still_holds() {
    let volume = r#"{"name":"G","id":"G","pos":[0,1000,0],"size":[3000,3000,3000],"is_gravity_volume":true,"gravity_direction":"down","gravity_strength":0.5}"#;
    let (mut w, mut s) = play(
        &terrain(|x, _| x.max(0.0) * 0.5, ""),
        [-1900.0, 40.0, -1900.0],
        volume,
        &[monster("falls", [400.0, 500.0, 0.0], ASLEEP), monster("m", [0.0, 64.0, 500.0], ASLEEP)],
    );
    run(&mut s, &mut w, 240);
    assert!(over(&s, &w, "falls").abs() < 1.0, "{}", over(&s, &w, "falls"));
    let m = at(&w, "m");
    for _ in 0..120 {
        s.step(&mut w, &TickInput::default());
        assert!(s.walk_thing(&mut w, m, 1.0, 0.0, 100.0));
        s.step_monster_ai(&mut w);
        assert!(over(&s, &w, "m").abs() < 1.0, "{}", over(&s, &w, "m"));
    }
    let far = 120.0 * fio_sim::TICK_DT * 100.0;
    assert!((pos(&w, "m")[0] - far).abs() < 0.1, "{:?} for {far}", pos(&w, "m"));
}

#[test]
fn a_crowd_on_hills_is_the_same_on_any_number_of_threads() {
    let play = || {
        let hill = |x: f64, z: f64| ((x + z).rem_euclid(512.0) - 256.0).abs() * 0.9;
        let things: Vec<String> = (0..200)
            .map(|i| monster(&format!("m{i}"), [(i % 20) as f64 * 90.0 - 900.0, 300.0, (i / 20) as f64 * 90.0 + 300.0], AWAKE))
            .collect();
        let (mut w, mut s) = play(&terrain(hill, ""), [0.0, 300.0, -400.0], "", &things);
        run(&mut s, &mut w, 240);
        w.things.pos.iter().map(|p| p.to_array().map(f64::to_bits)).collect::<Vec<_>>()
    };
    assert_eq!(fio_par::with_threads(1, play), fio_par::with_threads(4, play));
}

/// What hundreds of chasers cost on generated hills. `--ignored`, for the
/// figures.
#[test]
#[ignore]
fn terrain_cost() {
    let hills = r#""terrain_data":{"enabled":true,"solid":true,"seed":7,"biome":"rocky_mountains","chunk_size":1024,"mesh_scale":4,"min_chunk_x":-8,"max_chunk_x":7,"min_chunk_z":-8,"max_chunk_z":7}"#;
    for (ground, walk) in [("", false), (hills, false), (hills, true)] {
        let things: Vec<String> =
            (0..500).map(|i| monster(&format!("m{i}"), [(i % 25) as f64 * 90.0 - 1100.0, 64.0, (i / 25) as f64 * 90.0 - 900.0], AWAKE)).collect();
        let (mut w, mut s) = play(ground, [0.0, 3000.0, 0.0], r#"{"pos":[0,-8,0],"size":[8000,16,8000],"id":"f"}"#, &things);
        run(&mut s, &mut w, 100);
        let all = s.monsters.handles().to_vec();
        let mut ns = 0;
        for _ in 0..100 {
            s.step(&mut w, &TickInput::default());
            let t = std::time::Instant::now();
            if walk {
                all.iter().for_each(|&h| assert!(s.walk_thing(&mut w, h, 1.0, 0.5, 90.0)));
            }
            s.step_monster_ai(&mut w);
            ns += t.elapsed().as_nanos();
        }
        println!("terrain {} walked {walk}: {:.3} ms a tick", !ground.is_empty(), ns as f64 / 1e8);
    }
}

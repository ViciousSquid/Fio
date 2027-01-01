//! A walker that jumps (`jumps`) does it as a player with Space and W: as
//! high, and forwards, as fast as it runs (Rust only).

use fio_json::Value;
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::World;

/// As fast as a player runs, 300 a second.
const RUNS: &str = r#","speed_scale":3.33333"#;

/// A floor, `brushes`, the player at z 900, and one monster at z `from` whose
/// feet are on the floor.
fn play(from: i32, brushes: &str, more: &str) -> (World, PlaySession) {
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"id":"floor","pos":[0,-8,0],"size":[8192,16,8192]}}{brushes}],"things":[{{"type":"playerstart","pos":[0,48,900],"properties":{{"id":"start","primary":true}}}},{{"type":"monster","pos":[0,50,{from}],"properties":{{"id":"m","name":"M","health":100,"monster_type":"human","sprite_width":70,"sprite_height":100{RUNS}{more}}}}}]}}"#
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    s.players.vitals.god_mode = true;
    (w, s)
}

fn pos(w: &World) -> [f64; 3] {
    let t = &w.things;
    let is = |&r: &usize| t.props[r].get("name").and_then(Value::as_str) == Some("M");
    t.pos[(0..t.len()).find(is).unwrap()].to_array()
}

/// Where its feet are, and how far along, tick by tick.
fn run(w: &mut World, s: &mut PlaySession, ticks: usize) -> Vec<[f64; 3]> {
    let feet = |w: &World| pos(w).map(|v| v - 0.0);
    (0..ticks)
        .map(|_| {
            s.step(w, &TickInput::default());
            s.step_monster_ai(w);
            let [x, y, z] = feet(w);
            [x, y - 50.0, z]
        })
        .collect()
}

/// The jumps in it: where each began and ended.
fn jumps(way: &[[f64; 3]]) -> Vec<(usize, usize)> {
    let (mut all, mut from) = (Vec::new(), None);
    for (i, p) in way.iter().enumerate() {
        match (from, p[1] > 2.0) {
            (None, true) => from = Some(i),
            (Some(a), false) => {
                all.push((a, i));
                from = None;
            }
            _ => {}
        }
    }
    all
}

const WALKS: &str = r#","non_hostile":true,"wake_on_sight":false,"walk_to":"0 0 3500""#;

#[test]
fn it_jumps_forwards_in_a_fight_as_a_player_does() {
    let (mut w, mut s) = play(-100, "", r#","jumps":100,"keeps_off":300"#);
    let way = run(&mut w, &mut s, 400);
    let all = jumps(&way);
    println!("{} jumps", all.len());
    assert!(all.len() >= 2);
    for (a, b) in all {
        let high = way[a..b].iter().map(|p| p[1]).fold(0.0, f64::max);
        let took = (b - a) as f64 / 60.0;
        let fast = (way[b][2] - way[a][2]).abs() / took;
        println!("{high:.1} high, {took:.2} s, {fast:.0} a second");
        // A player gets 45 up, and is in the air for 0.67 s.
        assert!((36.0..=46.0).contains(&high), "{high}");
        assert!((0.5..=0.75).contains(&took), "{took}");
        assert!((280.0..=306.0).contains(&fast), "{fast}");
    }
}

#[test]
fn it_jumps_on_its_way_but_not_unless_it_does_such_things() {
    let hop = format!(r#"{WALKS},"jumps":100"#);
    let (mut w, mut s) = play(-3900, "", &hop);
    let way = run(&mut w, &mut s, 700);
    assert!(!jumps(&way).is_empty());
    for more in [WALKS, "", r#","jumps":0"#] {
        let (mut w, mut s) = play(-3000, "", more);
        let way = run(&mut w, &mut s, 400);
        assert!(jumps(&way).is_empty(), "{more}");
    }
}

/// A ledge too high to step up, right across its way: it gets on with a jump.
#[test]
fn one_that_is_stuck_jumps_up() {
    let ledge = r#",{"id":"ledge","pos":[0,29,2000],"size":[8192,58,4000]}"#;
    for (more, gets_up) in [(r#","jumps":1"#, true), ("", false)] {
        let (mut w, mut s) = play(-600, ledge, &format!("{WALKS}{more}"));
        let way = run(&mut w, &mut s, 600);
        let [_, y, z] = way[way.len() - 1];
        println!("{more}: {y:.0} up, at {z:.0}");
        assert_eq!(y > 56.0 && z > 100.0, gets_up, "{more}: {y} {z}");
    }
}

/// Not under a low ceiling, nor off into a pit.
#[test]
fn it_looks_before_it_jumps() {
    let low = r#",{"id":"roof","pos":[0,156,0],"size":[8192,16,8192]}"#;
    let (mut w, mut s) = play(-100, low, r#","jumps":100"#);
    assert!(jumps(&run(&mut w, &mut s, 400)).is_empty());
    // An island in the air, the player on another.
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"id":"a","pos":[0,992,0],"size":[900,16,900]}},{{"id":"b","pos":[0,992,1500],"size":[900,16,900]}},{{"id":"floor","pos":[0,-8,0],"size":[8192,16,8192]}}],"things":[{{"type":"playerstart","pos":[0,1048,1500],"properties":{{"id":"start","primary":true}}}},{{"type":"monster","pos":[0,1050,-300],"properties":{{"id":"m","name":"M","health":100,"monster_type":"human","sprite_width":70,"sprite_height":100,"keeps_off":1400,"jumps":100{RUNS}}}}}]}}"#
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    s.players.vitals.god_mode = true;
    let mut was_on = true;
    for p in run(&mut w, &mut s, 600) {
        // (Who walks off may; nobody jumps off.)
        let on = p[2].abs() < 450.0 && p[0].abs() < 450.0;
        assert!(!(was_on && !on && p[1] > 1002.0), "{p:?}");
        was_on = on;
    }
}

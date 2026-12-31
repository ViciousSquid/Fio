//! A monster nearer to a wall than it goes by itself: it fell there, or the
//! map has it there. It walks away; nobody walks through a wall by it.

use fio_json::Value;
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::World;

/// A floor, a tall wall along x at z 0, 32 thick, the player far off, and one
/// monster `at`.
fn play(at: [i32; 2], more: &str) -> (World, PlaySession) {
    let [x, z] = at;
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"id":"floor","pos":[0,-8,0],"size":[8192,16,8192]}},{{"id":"wall","pos":[0,256,0],"size":[2000,512,32]}}],"things":[{{"type":"playerstart","pos":[0,48,900],"properties":{{"id":"start","primary":true}}}},{{"type":"monster","pos":[{x},96,{z}],"properties":{{"id":"m","name":"M","health":100,"sprite_width":128,"sprite_height":192,"wake_on_sight":false{more}}}}}]}}"#
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let s = PlaySession::start(&mut w).unwrap();
    (w, s)
}

fn pos(w: &World) -> [f64; 3] {
    let t = &w.things;
    let is = |&r: &usize| t.props[r].get("name").and_then(Value::as_str) == Some("M");
    t.pos[(0..t.len()).find(is).unwrap()].to_array()
}

fn run(s: &mut PlaySession, w: &mut World, ticks: usize) {
    for _ in 0..ticks {
        s.step(w, &TickInput::default());
        s.step_monster_ai(w);
    }
}

/// However near, it goes where it is told, and to the player it hunts.
#[test]
fn one_too_near_a_wall_walks_away_from_it() {
    for z in [18, 40, 76] {
        for more in [r#","non_hostile":true,"walk_to":"0 0 700""#, ""] {
            let (mut w, mut s) = play([0, z], more);
            run(&mut s, &mut w, 240);
            assert!(pos(&w)[2] > 200.0, "{more:?}: {:?}", pos(&w));
        }
    }
}

/// Told to go behind the wall, it goes along it and round its end.
#[test]
fn one_too_near_a_wall_goes_round_it() {
    let run_on = r#","non_hostile":true,"walk_to":"-1500 0 -400""#;
    let (mut w, mut s) = play([-700, 18], run_on);
    run(&mut s, &mut w, 900);
    assert!(pos(&w)[2] < -100.0, "{:?}", pos(&w));
}

/// Behind the wall it does not come through it, however near it stands.
#[test]
fn one_too_near_a_wall_does_not_go_through_it() {
    for more in [r#","non_hostile":true,"walk_to":"0 0 700""#, ""] {
        for z in [-76, -50, -130] {
            let (mut w, mut s) = play([0, z], more);
            for _ in 0..40 {
                run(&mut s, &mut w, 10);
                let [x, _, z] = pos(&w);
                assert!(z < -16.0 || x.abs() > 1000.0, "{more:?}: {:?}", pos(&w));
            }
        }
    }
}

/// Two blocks, 96 high, that do not quite meet: a slit `wide` between them,
/// square to z or slanted, and one that goes from z `from` to where it is
/// told. How low its feet get over the blocks, and where it ends.
fn over_a_slit(wide: f64, slant: f64, from: i32, more: &str) -> (f64, [f64; 3]) {
    let len = (1.0 + slant * slant).sqrt();
    let (nx, nz) = (slant / len, 1.0 / len);
    let block = |id: &str, side: f64| {
        let planes = [
            ([0.0, 1.0, 0.0], 48.0),
            ([0.0, -1.0, 0.0], 48.0),
            ([1.0, 0.0, 0.0], 400.0),
            ([-1.0, 0.0, 0.0], 400.0),
            ([0.0, 0.0, 1.0], 400.0),
            ([0.0, 0.0, -1.0], 400.0),
            ([side * nx, 0.0, side * nz], -wide / 2.0),
        ];
        let of = |(n, d): &([f64; 3], f64)| format!(r#"{{"n":{n:?},"d":{d}}}"#);
        let planes: Vec<String> = planes.iter().map(of).collect();
        format!(
            r#"{{"id":"{id}","pos":[0,48,0],"size":[800,96,800],"geometry":{{"planes":[{}]}}}}"#,
            planes.join(",")
        )
    };
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"id":"floor","pos":[0,-8,0],"size":[8192,16,8192]}},{},{}],"things":[{{"type":"playerstart","pos":[0,48,1900],"properties":{{"id":"start","primary":true}}}},{{"type":"monster","pos":[0,192,{from}],"properties":{{"id":"m","name":"M","health":100,"sprite_width":128,"sprite_height":192,"wake_on_sight":false,"non_hostile":true{more}}}}}]}}"#,
        block("a", 1.0),
        block("b", -1.0)
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    let mut low = f64::INFINITY;
    for _ in 0..400 {
        run(&mut s, &mut w, 1);
        let [x, y, z] = pos(&w);
        if x.abs() < 380.0 && z.abs() < 380.0 {
            low = low.min(y - 96.0);
        }
    }
    (low, pos(&w))
}

/// Its middle over a slit far narrower than it is, it does not fall in:
/// walking over it, or stopping there. Into what is wide it falls.
#[test]
fn nobody_falls_into_a_slit() {
    for slant in [0.0, 0.57, -1.0, 2.0] {
        for wide in [0.5, 1.5, 12.0] {
            for from in [-200, 0] {
                let to = [r#","walk_to":"0 96 200""#, ""][usize::from(from == 0)];
                let (low, end) = over_a_slit(wide, slant, from, to);
                assert!(low > 95.0, "{wide} {slant} from {from}: {low} {end:?}");
            }
        }
    }
    let (low, end) = over_a_slit(90.0, 0.0, 0, "");
    assert!(low < 1.0, "{low} {end:?}");
}

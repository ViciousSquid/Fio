//! What rests on a brush that moves goes with it, asleep or not, near the
//! player or far away; nothing is passed through; and what is not on it is
//! not looked at.

use fio_sim::session::PlaySession;
use fio_world::{Handle, ObjectRef, World};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn brush(id: &str, [x, y, z]: [f64; 3], [w, h, d]: [f64; 3], more: &str) -> String {
    format!(r#"{{"id":"{id}","name":"{id}","pos":[{x},{y},{z}],"size":[{w},{h},{d}]{more}}}"#)
}

fn thing(kind: &str, id: &str, [x, y, z]: [f64; 3], more: &str) -> String {
    format!(
        r#"{{"type":"{kind}","pos":[{x},{y},{z}],"properties":{{"type":"{kind}","id":"{id}","name":"{id}"{more}}}}}"#
    )
}

/// A crate of side 16, its middle at `at`.
fn a_crate(id: &str, at: [f64; 3]) -> String {
    let more = r#","model_path":"m.obj","mass":20,"physics_enabled":true,"no_collision":false,"collision_size":[16,16,16]"#;
    thing("prop_physics", id, at, more)
}

/// A lift: a brush 96 wide and 16 high, its top at 0 where `at` is.
fn lift(at: [f64; 3], way: [i32; 3], distance: f64, speed: f64, more: &str) -> String {
    let [x, y, z] = way;
    let more = format!(
        r#","is_mover":true,"speed":{speed},"distance":{distance},"direction":[{x},{y},{z}]{more}"#
    );
    brush(
        "lift",
        [at[0], at[1] - 8.0, at[2]],
        [96.0, 16.0, 96.0],
        &more,
    )
}

struct Play {
    w: World,
    s: PlaySession,
}

const PLAYER: [f64; 3] = [-400.0, 48.0, 0.0];

/// The player stands on a floor of their own, away from the lift.
fn play(brushes: &[String], things: &[String]) -> Play {
    let mut b = vec![brush(
        "floor",
        [-400.0, -8.0, 0.0],
        [128.0, 16.0, 128.0],
        "",
    )];
    let mut t = vec![thing("playerstart", "Start", PLAYER, r#","primary":true"#)];
    b.extend_from_slice(brushes);
    t.extend_from_slice(things);
    let doc = format!(
        r#"{{"version":5,"mass_unit":"kg","brushes":[{}],"things":[{}]}}"#,
        b.join(","),
        t.join(",")
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let s = PlaySession::start_in(&mut w, &root()).unwrap();
    Play { w, s }
}

impl Play {
    fn run(&mut self, ticks: usize) {
        for _ in 0..ticks {
            self.s.tick_on(&mut self.w);
        }
    }

    fn tell(&mut self, id: &str, input: &str) {
        self.s.fire_input(&mut self.w, id, input, "");
    }

    fn handle(&self, id: &str) -> Handle {
        match self.w.lookup_id(id).unwrap() {
            ObjectRef::Brush(h) | ObjectRef::Thing(h) => h,
        }
    }

    fn mover(&self, id: &str) -> [f64; 3] {
        let movers = &self.s.gameplay.state.movers;
        movers.position_of(self.handle(id)).unwrap()
    }

    fn at(&self, id: &str) -> [f64; 3] {
        let row = self.w.things.row(self.handle(id)).unwrap();
        self.w.things.pos[row].to_array()
    }

    fn row(&self, id: &str) -> usize {
        self.s.props.row_of(self.handle(id)).unwrap()
    }

    fn asleep(&self, id: &str) -> bool {
        !self.s.props.soma.rows.awake[self.row(id)]
    }

    /// How far the thing is from where it would be, had it stood still on
    /// the lift since that was at `lift` and it at `then`.
    fn off(&self, id: &str, then: [f64; 3], lift: [f64; 3]) -> f64 {
        let (now, l) = (self.at(id), self.mover("lift"));
        let d = |k: usize| (now[k] - then[k]) - (l[k] - lift[k]);
        d(0).abs().max(d(1).abs()).max(d(2).abs())
    }

    /// `ticks` with the lift going, each thing on it all the way: as near
    /// where it stood on it as the bodies' step (every second tick) lets it:
    /// a tick behind, and a mover goes three times its speed halfway.
    fn rides(&mut self, ids: &[&str], ticks: usize, speed: f64) {
        let lift = self.mover("lift");
        let then: Vec<[f64; 3]> = ids.iter().map(|id| self.at(id)).collect();
        for t in 0..ticks {
            self.run(1);
            for (id, &then) in ids.iter().zip(&then) {
                let off = self.off(id, then, lift);
                assert!(
                    off <= speed / 20.0 + 1.0,
                    "tick {t}: {id} is {off} off its place: {:?}, the lift at {:?}",
                    self.at(id),
                    self.mover("lift")
                );
            }
        }
        let l = self.mover("lift");
        assert!((0..3).any(|k| (l[k] - lift[k]).abs() > 10.0), "it went");
    }
}

/// Rested on a lift since Play began, asleep, then the lift goes.
fn goes_along(way: [i32; 3], speed: f64) {
    let mut p = play(
        &[lift([0.0; 3], way, 400.0, speed, "")],
        &[a_crate("crate", [10.0, 8.0, -5.0])],
    );
    p.run(90);
    assert!(p.asleep("crate"));
    p.tell("lift", "Open");
    p.rides(&["crate"], (400.0 / speed * 60.0) as usize, speed);
}

#[test]
fn up() {
    goes_along([0, 1, 0], 64.0);
    goes_along([0, 1, 0], 200.0);
}

#[test]
fn down() {
    goes_along([0, -1, 0], 64.0);
    goes_along([0, -1, 0], 200.0);
}

#[test]
fn sideways() {
    goes_along([1, 0, 0], 64.0);
    goes_along([0, 0, -1], 200.0);
}

/// Faster than the crate is high in a step of the bodies.
#[test]
fn very_fast() {
    goes_along([0, 1, 0], 800.0);
}

#[test]
fn round_with_a_turning_brush() {
    let turns = r#","is_mover":true,"speed":45,"distance":0,"rotate":true,"rot_axis":[0,1,0]"#;
    let mut p = play(
        &[brush("lift", [0.0, -8.0, 0.0], [200.0, 16.0, 200.0], turns)],
        &[a_crate("crate", [70.0, 8.0, 0.0])],
    );
    p.run(90);
    assert!(p.asleep("crate"));
    p.tell("lift", "Open");
    let start = p.s.gameplay.state.movers.movers[0].rot_angle;
    for t in 0..120 {
        p.run(1);
        let turned = (p.s.gameplay.state.movers.movers[0].rot_angle - start).to_radians();
        let at = p.at("crate");
        let want = [70.0 * turned.cos(), 8.0, -70.0 * turned.sin()];
        let off = (0..3).map(|k| (at[k] - want[k]).abs()).fold(0.0, f64::max);
        assert!(off < 2.0, "tick {t}: {at:?}, wanted {want:?}");
    }
    assert!(p.s.gameplay.state.movers.movers[0].rot_angle > 80.0);
    // And has turned as far itself.
    let turn = p.s.props.soma.rows.orientation[p.row("crate")];
    let angle = 2.0 * turn[2].atan2(turn[0]).to_degrees();
    let table = p.s.gameplay.state.movers.movers[0].rot_angle;
    assert!((angle - table).abs() < 3.0, "{angle}, the table {table}");
}

#[test]
fn on_a_door_that_opens() {
    let door = r#","is_door":true,"door_direction":"up","door_speed":100,"door_distance":200,"door_open_time":60"#;
    let mut p = play(
        &[brush("lift", [0.0, -8.0, 0.0], [96.0, 16.0, 96.0], door)],
        &[a_crate("crate", [10.0, 8.0, -5.0])],
    );
    p.run(90);
    assert!(p.asleep("crate"));
    p.tell("lift", "Open");
    p.rides(&["crate"], 60, 100.0);
}

#[test]
fn on_a_door_that_swings() {
    let door = r#","is_door":true,"door_mode":"swing","door_swing_angle":90,"door_speed":100,"door_open_time":60,"door_swing_side":"positive""#;
    let mut p = play(
        &[brush("lift", [0.0, -8.0, 0.0], [200.0, 16.0, 40.0], door)],
        &[a_crate("crate", [50.0, 8.0, 0.0])],
    );
    p.run(90);
    p.tell("lift", "Open");
    let half = |p: &Play| {
        let (at, d) = (p.at("crate"), &p.s.gameplay.state.movers.doors[0]);
        let (a, turn) = (d.swing_now.to_radians(), 50.0);
        let want = [d.pos[0] + turn * a.cos(), 8.0, d.pos[2] - turn * a.sin()];
        let off = (0..3).map(|k| (at[k] - want[k]).abs());
        (off.fold(0.0, f64::max), d.swing_now)
    };
    for t in 0..240 {
        p.run(1);
        let (off, turned) = half(&p);
        assert!(off < 3.0, "tick {t}: {off} off, turned {turned}");
    }
    assert!(half(&p).1.abs() > 80.0, "it swung");
}

/// A crate over the joint of two brushes that go as one; and a third part of
/// the group, a rail, against it.
#[test]
fn on_a_group_of_brushes() {
    let group = r#","brush_group":"g""#;
    let lead = lift([-48.0, 0.0, 0.0], [0, 1, 0], 400.0, 100.0, group);
    let more = |id: &str, at, size| brush(id, at, size, group);
    let mut p = play(
        &[
            lead,
            more("half", [48.0, -8.0, 0.0], [96.0, 16.0, 96.0]),
            more("rail", [0.0, 20.0, 12.0], [96.0, 40.0, 8.0]),
        ],
        &[
            a_crate("crate", [0.0, 8.0, 0.0]),
            a_crate("over", [1.0, 24.0, 0.0]),
        ],
    );
    p.run(60);
    p.tell("lift", "Open");
    p.run(2);
    for _ in 0..120 {
        p.run(1);
        assert!(p.asleep("crate") && p.asleep("over"), "carried as it lies");
    }
    p.rides(&["crate", "over"], 60, 100.0);
}

/// The player on a crate on a lift.
#[test]
fn the_player_goes_with_the_crate_they_stand_on() {
    let big = a_crate("crate", [0.0, 24.0, 0.0]).replace("[16,16,16]", "[48,48,48]");
    let big = big.replace("\"mass\":20", "\"mass\":500");
    let mut p = play(&[lift([0.0; 3], [0, 1, 0], 400.0, 80.0, "")], &[big]);
    p.put([0.0, 100.0, 0.0]);
    p.run(90);
    let above = |p: &Play| f64::from(p.s.players.body.pos.y) - p.at("crate")[1];
    let then = above(&p);
    p.tell("lift", "Open");
    for t in 0..200 {
        p.run(1);
        assert!((above(&p) - then).abs() < 6.0, "tick {t}: {}", above(&p));
    }
    assert!(p.at("crate")[1] > 200.0);
}

/// On a model met as its triangles that rides a lift, and on one that turns:
/// the map of a recording from Python, which leaves both drums behind.
#[test]
fn on_models_that_are_carried_and_that_turn() {
    let map = root().join("fio-rs/diff/fixtures/play_inputs/maps/stands_on_meshes.json");
    let doc = fio_json::parse_bytes(&std::fs::read(map).unwrap()).unwrap();
    let mut w = World::from_level(&doc).unwrap();
    let s = PlaySession::start_in(&mut w, &root()).unwrap();
    let mut p = Play { w, s };
    let named = |p: &Play, name: &str| {
        let things = &p.w.things;
        let row = (0..things.len()).find(|&r| &*things.names[r] == name);
        things.pos[row.unwrap()].to_array()
    };
    p.run(60);
    let above = |p: &Play| named(p, "on_riding")[1] - named(p, "riding")[1];
    let (then, drum) = (above(&p), named(&p, "on_wheel"));
    for t in 0..400 {
        p.run(1);
        // (The lift goes 288 a second at its fastest.)
        assert!((above(&p) - then).abs() < 6.0, "tick {t}: {}", above(&p));
    }
    // Round the wheel's middle, no nearer and no further.
    let now = named(&p, "on_wheel");
    let far = |d: [f64; 3]| (d[0] - 300.0).hypot(d[2]);
    assert!((far(now) - far(drum)).abs() < 1.0, "{drum:?}, then {now:?}");
    let went = (now[0] - drum[0]).hypot(now[2] - drum[2]);
    assert!(went > 10.0, "{drum:?}, then {now:?}");
}

/// A brush of these planes round its middle: `(normal, distance)`.
fn cut(half: [f64; 3], more: &[([f64; 3], f64)]) -> String {
    let mut planes = Vec::new();
    for k in 0..3 {
        for sign in [1.0, -1.0] {
            let mut n = [0.0; 3];
            n[k] = sign;
            planes.push((n, half[k]));
        }
    }
    planes.extend_from_slice(more);
    let of = |(n, d): &([f64; 3], f64)| {
        format!(
            r#"{{"n":[{},{},{}],"d":{d},"texture":"default.png"}}"#,
            n[0], n[1], n[2]
        )
    };
    let planes: Vec<String> = planes.iter().map(of).collect();
    format!(r#","geometry":{{"planes":[{}]}}"#, planes.join(","))
}

/// On the flat of a lift with a corner cut off, and none of it past the cut.
#[test]
fn on_a_clipped_brush() {
    let half = 0.5f64.sqrt();
    let corner = cut([48.0, 8.0, 48.0], &[([half, 0.0, half], 40.0)]);
    for way in [[0, 1, 0], [0, -1, 0], [1, 0, 0]] {
        let mut p = play(
            &[lift([0.0; 3], way, 400.0, 80.0, &corner)],
            &[
                a_crate("crate", [-10.0, 8.0, -5.0]),
                a_crate("over", [-10.0, 24.0, -5.0]),
                a_crate("past", [40.0, 8.0, 40.0]),
            ],
        );
        p.run(60);
        assert!(p.at("past")[1] < -100.0, "nothing is there");
        assert!(p.asleep("crate") && p.asleep("over"));
        p.tell("lift", "Open");
        p.run(4);
        assert!(p.asleep("crate") && p.asleep("over"), "carried as it lies");
        p.rides(&["crate", "over"], 200, 80.0);
    }
}

/// On a lift whose top slopes: held by friction, it does not slide off for
/// being carried, on the way or when the lift stops.
#[test]
fn on_a_sloped_brush() {
    let a = 12f64.to_radians();
    let slope = cut([48.0, 24.0, 48.0], &[([a.sin(), a.cos(), 0.0], 10.0)]);
    for way in [[0, 1, 0], [0, -1, 0], [0, 0, 1]] {
        let mut p = play(
            &[lift([0.0; 3], way, 400.0, 80.0, &slope)],
            &[a_crate("crate", [0.0, 14.0, 0.0])],
        );
        p.run(120);
        assert!(p.asleep("crate"), "it holds: {:?}", p.at("crate"));
        let turn = p.s.props.soma.rows.orientation[p.row("crate")];
        assert!(turn[3].abs() > 0.08, "it lies on the slope: {turn:?}");
        let (at, l) = (p.at("crate"), p.mover("lift"));
        p.tell("lift", "Open");
        p.rides(&["crate"], 200, 80.0);
        p.tell("lift", "Stop");
        p.run(40);
        assert!(p.asleep("crate") && p.off("crate", at, l) < 0.01);
        assert_eq!(p.s.props.soma.rows.orientation[p.row("crate")], turn);
    }
}

/// Where a volume pulls up, or to the side, a mover's other face is its top.
#[test]
fn under_a_gravity_volume() {
    // (The way it pulls, and from the lift's middle to a crate on it.)
    for (pull, on) in [("up", [0.0, -1.0, 0.0]), ("east", [-1.0, 0.0, 0.0])] {
        for way in [[0, 1, 0], [0, -1, 0], [1, 0, 0], [0, 0, 1]] {
            let chamber = format!(
                r#","is_gravity_volume":true,"gravity_direction":"{pull}","gravity_strength":1.0,"gravity_enabled":true"#
            );
            let chamber = brush("chamber", [0.0; 3], [1600.0; 3], &chamber);
            let [x, y, z] = way;
            let more =
                format!(r#","is_mover":true,"speed":80,"distance":400,"direction":[{x},{y},{z}]"#);
            let cube = brush("lift", [0.0; 3], [64.0; 3], &more);
            let at = |far: f64| on.map(|v| v * far);
            // (A mover's side holds a body that is pulled to it only once that
            // is some way in, whether it moves or not; so no stack there.)
            let (sunk, ids) = match pull {
                "up" => (1.0, &["crate", "over"][..]),
                _ => (4.0, &["crate"][..]),
            };
            let far = [40.0, 56.0];
            let crates = ids.iter().zip(far).map(|(id, far)| a_crate(id, at(far)));
            let mut p = play(&[cube, chamber], &crates.collect::<Vec<_>>());
            p.run(90);
            for (id, far) in ids.iter().zip(far) {
                let (now, want) = (p.at(id), at(far));
                let near = (0..3).all(|k| (now[k] - want[k]).abs() <= sunk);
                assert!(near && p.asleep(id), "{pull}: {id} at {now:?}");
            }
            p.tell("lift", "Open");
            p.rides(ids, 200, 80.0);
            assert!(ids.iter().all(|id| p.asleep(id)), "{pull} {way:?}");
        }
    }
}

/// Dropped on a lift that goes already: it comes to rest there and is taken.
#[test]
fn what_falls_on_a_lift_on_its_way_stays_on_it() {
    let mut p = play(
        &[lift([0.0; 3], [1, 0, 0], 4000.0, 60.0, "")],
        &[a_crate("crate", [0.0, 60.0, 0.0])],
    );
    p.tell("lift", "Open");
    p.run(90);
    assert!(p.asleep("crate"));
    p.rides(&["crate"], 400, 60.0);
}

const STACK: [&str; 4] = ["a", "b", "c", "d"];

fn stack(y: f64) -> Vec<String> {
    let at = |k: usize| [k as f64, y + 8.0 + 16.0 * k as f64, 0.0];
    let of = |(k, id): (usize, &&str)| a_crate(id, at(k));
    STACK.iter().enumerate().map(of).collect()
}

#[test]
fn a_stack() {
    for way in [[0, 1, 0], [0, -1, 0], [1, 0, 0]] {
        let mut p = play(&[lift([0.0; 3], way, 400.0, 100.0, "")], &stack(0.0));
        p.run(90);
        assert!(STACK.iter().all(|id| p.asleep(id)));
        p.tell("lift", "Open");
        p.rides(&STACK, 240, 100.0);
    }
}

#[test]
fn it_rests_when_the_lift_stands_and_goes_again_with_it() {
    let mut p = play(
        &[lift([0.0; 3], [0, 1, 0], 400.0, 80.0, "")],
        &[a_crate("crate", [0.0, 8.0, 0.0])],
    );
    p.run(60);
    p.tell("lift", "Open");
    p.rides(&["crate"], 90, 80.0);
    for _ in 0..3 {
        p.tell("lift", "Stop");
        p.run(60);
        assert!(p.asleep("crate"), "it stands");
        let (at, l) = (p.at("crate"), p.mover("lift"));
        assert!((at[1] - l[1] - 16.0).abs() < 0.6, "{at:?} on {l:?}");
        p.tell("lift", "Open");
        p.rides(&["crate"], 40, 80.0);
    }
}

/// Up against a ceiling, and along into a wall: held there.
#[test]
fn nothing_is_passed_through() {
    let roof = brush("roof", [0.0, 108.0, 0.0], [400.0, 16.0, 400.0], "");
    let mut p = play(
        &[lift([0.0; 3], [0, 1, 0], 92.0, 100.0, ""), roof],
        &[a_crate("crate", [0.0, 8.0, 0.0])],
    );
    p.run(60);
    p.tell("lift", "Open");
    for _ in 0..70 {
        p.run(1);
        // (The lift leaves it half its height at the top.)
        assert!(p.at("crate")[1] < 100.0, "{:?}", p.at("crate"));
    }
    for speed in [100.0, 1500.0] {
        let wall = brush("wall", [100.0, 20.0, 0.0], [8.0, 200.0, 400.0], "");
        let train = lift([0.0, -90.0, 0.0], [1, 0, 0], 30.0, speed / 4.0, "");
        let mut p = play(&[train, wall], &[a_crate("crate", [40.0, -82.0, 0.0])]);
        p.run(60);
        p.tell("lift", "Open");
        p.run(120);
        assert!(p.at("crate")[0] < 92.0, "short of the wall");
        let wall = brush("wall", [100.0, 20.0, 0.0], [8.0, 300.0, 400.0], "");
        let train = lift([0.0, -90.0, 0.0], [1, 0, 0], 250.0, speed, "");
        let mut p = play(&[train, wall], &[a_crate("crate", [40.0, -82.0, 0.0])]);
        p.run(60);
        p.tell("lift", "Open");
        for t in 0..30 {
            p.run(1);
            let at = p.at("crate");
            assert!(at[0] < 88.6, "tick {t}, {speed}: {at:?}, through the wall");
        }
    }
}

/// A door that shuts on a sleeping crate pushes it on; a lift that comes up
/// from below takes it with it.
#[test]
fn what_a_mover_comes_against_gives_way() {
    let ground = brush("ground", [0.0, -8.0, 0.0], [600.0, 16.0, 600.0], "");
    for speed in [60.0, 240.0] {
        let more =
            format!(r#","is_mover":true,"speed":{speed},"distance":150,"direction":[1,0,0]"#);
        let gate = brush("lift", [-60.0, 40.0, 0.0], [16.0, 78.0, 96.0], &more);
        let mut p = play(
            &[ground.clone(), gate],
            &[a_crate("crate", [0.0, 8.0, 0.0])],
        );
        p.run(60);
        assert!(p.asleep("crate"));
        p.tell("lift", "Open");
        for _ in 0..(150.0 / speed * 60.0) as usize {
            p.run(1);
            let (at, gate) = (p.at("crate"), p.mover("lift"));
            assert!(at[0] > gate[0], "{speed}: {at:?}, the gate at {gate:?}");
        }
        assert!(p.at("crate")[0] > 90.0, "{speed}: {:?}", p.at("crate"));
        assert!((p.at("crate")[1] - 8.0).abs() < 2.0, "{:?}", p.at("crate"));
    }
    // A shaft in the floor, the crate over it on two beams.
    let beams = [-14.0, 14.0].map(|x| {
        let id = if x < 0.0 { "west" } else { "east" };
        brush(id, [x, -4.0, 0.0], [16.0, 8.0, 200.0], "")
    });
    let more = r#","is_mover":true,"speed":120,"distance":160,"direction":[0,1,0]"#;
    let post = brush("lift", [0.0, -70.0, 0.0], [10.0, 16.0, 40.0], more);
    let [west, east] = beams;
    let mut p = play(&[west, east, post], &[a_crate("crate", [0.0, 8.0, 0.0])]);
    p.run(60);
    p.tell("lift", "Open");
    p.run(5);
    assert!(p.asleep("crate"), "nothing has come to it yet");
}

/// One that lies beside a lift, or on a floor its way crosses, is not taken.
#[test]
fn only_what_is_on_it_goes() {
    let ledge = brush("ledge", [100.0, -8.0, 0.0], [100.0, 16.0, 96.0], "");
    let mut p = play(
        &[lift([0.0; 3], [0, 1, 0], 400.0, 80.0, ""), ledge],
        &[
            a_crate("crate", [0.0, 8.0, 0.0]),
            a_crate("beside", [60.0, 8.0, 0.0]),
        ],
    );
    p.run(60);
    let then = p.at("beside");
    p.tell("lift", "Open");
    p.rides(&["crate"], 60, 80.0);
    assert!(p.asleep("beside"));
    assert_eq!(p.at("beside"), then);
}

/// A brush made prop_physics that is pushed takes what rests on it along,
/// though that has rested on it since Play began.
#[test]
fn on_a_physics_brush() {
    let ground = brush("ground", [0.0, -8.0, 0.0], [2000.0, 16.0, 600.0], "");
    let slab = r#","is_physics":true,"physics_density":1,"physics_friction":0.55"#;
    let slab = brush("slab", [0.0, 8.0, 0.0], [96.0, 16.0, 96.0], slab);
    for (big_world, stay) in [(false, 0), (true, 1)] {
        let mut things = vec![a_crate("crate", [0.0, 24.0, 0.0])];
        things.push(a_crate("over", [0.0, 40.0, 0.0]));
        if big_world {
            things.push(thing("BigWorld", "Big", [0.0; 3], RADII));
        }
        let mut p = play(&[ground.clone(), slab.clone()], &things);
        p.run(60);
        for _ in 0..stay {
            // Away, so that the crates are parked, and back.
            p.put([9000.0, 0.0, 0.0]);
            p.run(3);
            assert!(p.s.props.row_of(p.handle("crate")).is_none());
            p.put(PLAYER);
            p.run(60);
        }
        assert!(p.asleep("crate") && p.asleep("over"));
        let row = p.s.props.row_of_brush(p.handle("slab")).unwrap();
        // (Gently: the crates' friction holds.)
        for k in 1..60 {
            p.s.props.soma.wake(row, Some([f64::from(k), 0.0, 0.0]));
            p.run(1);
        }
        let slab = p.s.props.soma.rows.position[row];
        assert!(slab[0] > 25.0, "{slab:?}");
        for id in ["crate", "over"] {
            let at = p.at(id);
            let on = (at[0] - slab[0]).abs() < 24.0 && at[0] > 10.0;
            assert!(on, "{id} {at:?} on {slab:?}");
        }
    }
}

const FAR: f64 = 20_000.0;
const RADII: &str = r#","activation_radius":1000,"deactivation_radius":1400"#;

impl Play {
    fn put(&mut self, to: [f64; 3]) {
        self.s.players.body.pos = to.map(|v| v as f32).into();
        self.s.players.body.velocity = Default::default();
    }

    fn on_disk(&mut self, name: &str) {
        let dir = std::env::temp_dir().join(format!("fio-carry-{name}-{}", std::process::id()));
        let store = fio_sim::streaming::page_store::StoreOptions {
            dir,
            ..Default::default()
        };
        let options = fio_sim::streaming::paging::PagingOptions { store, map: None };
        assert!(self.s.stream_from_disk(&mut self.w, &options));
    }
}

/// A map with a train far away and crates on it, parked since Play began.
fn far_train(way: f64, speed: f64) -> Play {
    let at = [if way < 0.0 { FAR } else { 0.0 }, 0.0, 300.0];
    let east = way.signum() as i32;
    let train = lift(at, [east, 0, 0], way.abs(), speed, "");
    let rock = brush("rock", [FAR, -300.0, 0.0], [64.0; 3], "");
    let mut things = stack(0.0);
    for t in &mut things {
        *t = t.replacen("\"pos\":[", &format!("\"pos\":[{}", at[0] as i64 / 10), 1);
        *t = t.replace(",0],\"properties\"", ",300],\"properties\"");
    }
    things.push(thing("BigWorld", "Big", [0.0; 3], RADII));
    play(&[train, rock], &things)
}

/// It comes to the player with the crates on it, and takes them away again.
#[test]
fn a_train_from_far_away_brings_what_it_has_on_it() {
    let mut p = far_train(-FAR, 3000.0);
    let then: Vec<[f64; 3]> = STACK.iter().map(|id| p.at(id)).collect();
    let start = p.mover("lift");
    assert!((then[0][0] - FAR).abs() < 10.0, "{then:?}");
    p.run(30);
    let parked = |p: &Play| p.s.props.row_of(p.handle("a")).is_none();
    assert!(parked(&p));
    p.tell("lift", "Open");
    let (mut near, mut gone) = (0, 0);
    for t in 0..1000 {
        p.run(1);
        for (id, &then) in STACK.iter().zip(&then) {
            let off = p.off(id, then, start);
            // (Four times 3000 at its fastest, a tick behind.)
            assert!(off < 205.0, "tick {t}: {id} {off} off, {:?}", p.at(id));
        }
        match parked(&p) {
            false => near += 1,
            true if near > 0 => gone += 1,
            true => {}
        }
    }
    assert!(near > 100 && gone > 100, "{near} ticks near, then {gone}");
}

/// A lift far away takes its crates up; whoever goes there finds them on it.
#[test]
fn a_lift_far_away_has_its_crates_on_it() {
    let far = lift([FAR, 0.0, 300.0], [0, 1, 0], 300.0, 100.0, "");
    let mut things = vec![
        a_crate("crate", [FAR, 8.0, 300.0]),
        a_crate("over", [FAR, 24.0, 300.0]),
    ];
    let hidden = a_crate("hidden", [FAR + 30.0, 8.0, 300.0]);
    things.push(hidden.replace("\"mass\"", "\"hidden\":true,\"mass\""));
    things.push(thing("BigWorld", "Big", [0.0; 3], RADII));
    let mut p = play(&[far], &things);
    p.run(10);
    p.tell("lift", "Open");
    p.run(100);
    p.tell("lift", "Stop");
    p.run(4);
    let up = p.mover("lift")[1] + 8.0;
    assert!(up > 60.0);
    let there = |p: &Play| {
        assert!(
            (p.at("crate")[1] - up - 8.0).abs() < 0.6,
            "{:?}",
            p.at("crate")
        );
        assert!(
            (p.at("over")[1] - up - 24.0).abs() < 1.2,
            "{:?}",
            p.at("over")
        );
        assert_eq!(p.at("hidden")[1], 8.0, "that is not there");
    };
    there(&p);
    p.put([FAR + 20.0, up + 120.0, 300.0]);
    p.run(3);
    assert!(p.s.props.row_of(p.handle("crate")).is_some());
    there(&p);
}

/// The same where a volume pulls up: they hang under it.
#[test]
fn a_lift_far_away_under_a_gravity_volume_has_its_crates_on_it() {
    let far = lift([FAR, 8.0, 300.0], [0, -1, 0], 300.0, 100.0, "");
    let pull = r#","is_gravity_volume":true,"gravity_direction":"up","gravity_strength":1.0,"gravity_enabled":true"#;
    let chamber = brush("chamber", [FAR, 0.0, 300.0], [1200.0; 3], pull);
    let things = [
        a_crate("crate", [FAR, -16.0, 300.0]),
        a_crate("over", [FAR, -32.0, 300.0]),
        thing("BigWorld", "Big", [0.0; 3], RADII),
    ];
    let mut p = play(&[far, chamber], &things);
    p.run(10);
    p.tell("lift", "Open");
    p.rides(&["crate", "over"], 100, 100.0);
    p.put([FAR + 300.0, -200.0, 300.0]);
    p.rides(&["crate", "over"], 60, 100.0);
    assert!(p.s.props.row_of(p.handle("crate")).is_some());
}

/// The bodies of a far cell are not made as Play starts. Those on a train
/// are when it leaves, and go with it exactly as if they had been there.
#[test]
fn bodies_yet_to_be_made_go_with_their_train() {
    let mut p = far_train(-FAR, 3000.0);
    assert_eq!(p.s.unmade().1, 4);
    let mut all = far_train(-FAR, 3000.0);
    all.s.make_everything(&mut all.w);
    assert_eq!(all.s.unmade().1, 0);
    let mut near = 0;
    for t in 0..700 {
        if t == 20 {
            assert_eq!(p.s.unmade().1, 4, "the train stands");
            p.tell("lift", "Open");
            all.tell("lift", "Open");
        }
        p.run(1);
        all.run(1);
        assert_eq!(state(&p), state(&all), "tick {t}");
        near += usize::from(p.s.props.row_of(p.handle("a")).is_some());
    }
    assert_eq!(p.s.unmade().1, 0);
    assert!(near > 100, "{near} ticks near");
}

/// A mover comes to where a body is yet to be made, and stands under it. Once
/// that is there, it goes on with the mover.
#[test]
fn a_mover_that_comes_to_bodies_yet_to_be_made_takes_them_on() {
    let train = lift([0.0, 0.0, 300.0], [1, 0, 0], FAR, 3000.0, "");
    let rock = brush("rock", [FAR, -300.0, 0.0], [64.0; 3], "");
    let there = |id: &str, y: f64| a_crate(id, [FAR, y, 300.0]);
    let things = [
        there("crate", 8.0),
        there("over", 24.0),
        thing("BigWorld", "Big", [0.0; 3], RADII),
    ];
    let mut p = play(&[train, rock], &things);
    p.run(10);
    p.tell("lift", "Open");
    while p.mover("lift")[0] < FAR {
        p.run(1);
    }
    p.tell("lift", "Stop");
    p.run(10);
    assert_eq!(p.s.unmade().1, 2, "nobody has been near");
    let at = p.mover("lift")[0];
    assert!((at - FAR).abs() < 5.0);
    p.put([FAR, 200.0, 0.0]);
    p.run(60);
    assert!(p.s.unmade().1 == 0 && p.asleep("crate") && p.asleep("over"));
    p.tell("lift", "Close");
    p.rides(&["crate", "over"], 40, 3000.0);
}

/// Everything there is to know of the bodies, to the bit.
fn state(p: &Play) -> Vec<u64> {
    let mut out = Vec::new();
    for r in 0..p.w.things.len() {
        out.extend(p.w.things.pos[r].to_array().map(f64::to_bits));
    }
    let b = &p.s.props.soma.rows;
    for i in 0..b.len() {
        out.extend(b.position[i].map(f64::to_bits));
        out.extend(b.orientation[i].map(f64::to_bits));
        out.extend(b.velocity[i].map(f64::to_bits));
        out.push(u64::from(b.awake[i]));
    }
    out
}

#[test]
fn the_same_on_any_number_of_cores_and_with_far_cells_on_the_disk() {
    let run = |workers: usize, disk: bool| {
        fio_par::with_threads(workers, || {
            let mut p = far_train(-FAR, 3000.0);
            if disk {
                p.on_disk("train");
            }
            assert_eq!(p.s.unmade().1, 4);
            p.tell("lift", "Open");
            let mut all = Vec::new();
            for _ in 0..60 {
                p.run(10);
                all.push(state(&p));
            }
            all
        })
    };
    let one = run(1, false);
    assert_eq!(one, run(4, false));
    assert_eq!(one, run(1, true));
}

/// A save is put back with the lift up and the crate on it: the lift does
/// not carry it from where it was before the load.
#[test]
fn a_load_carries_nothing() {
    let mut p = play(
        &[lift([0.0; 3], [0, 1, 0], 400.0, 80.0, "")],
        &[a_crate("crate", [0.0, 8.0, 0.0])],
    );
    p.run(30);
    p.tell("lift", "Open");
    p.run(100);
    p.tell("lift", "Stop");
    p.run(40);
    let saved = p.s.capture_save(&p.w, "m", "now");
    let (at, l) = (p.at("crate"), p.mover("lift"));
    p.tell("lift", "Close");
    p.run(60);
    assert!(l[1] - p.mover("lift")[1] > 20.0);
    let plan = fio_format::savegame::plan(saved, None, "m", false).unwrap();
    p.s.restore_save(&mut p.w, plan);
    for _ in 0..30 {
        p.run(1);
        let off = p.off("crate", at, l);
        assert!(off < 1.0, "{off}: {:?}", p.at("crate"));
    }
    p.tell("lift", "Open");
    p.rides(&["crate"], 40, 80.0);
}

/// With five thousand crates at rest elsewhere, a lift that goes has nobody
/// look at them, and one that stands costs nothing at all.
#[test]
fn what_is_elsewhere_is_not_looked_at() {
    let ground = brush("ground", [3000.0, -8.0, 0.0], [3000.0, 16.0, 3000.0], "");
    let mut things: Vec<String> = (0..5000)
        .map(|k| {
            let at = [(k % 71) as f64 * 32.0, 8.0, (k / 71) as f64 * 32.0];
            a_crate(&format!("c{k}"), [at[0] + 1900.0, at[1], at[2] - 1100.0])
        })
        .collect();
    things.push(a_crate("crate", [0.0, 8.0, 0.0]));
    let mut p = play(
        &[ground, lift([0.0; 3], [0, 1, 0], 400.0, 80.0, "")],
        &things,
    );
    p.run(60);
    assert_eq!(p.s.props.soma.cells_cost(), [0, 0], "no mover has moved");
    p.tell("lift", "Open");
    p.run(2);
    let [_, filed] = p.s.props.soma.cells_cost();
    assert_eq!(filed, 5001, "each once");
    p.run(60);
    let [looked, now] = p.s.props.soma.cells_cost();
    assert!(
        looked <= 31 * 16 && now <= filed + 31 * 2,
        "{looked}, {now}"
    );
    let awake = p.s.props.soma.rows.awake.iter().filter(|a| **a).count();
    assert_eq!(awake, 0, "it sleeps on");
}

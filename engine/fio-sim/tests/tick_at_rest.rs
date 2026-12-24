//! What a tick costs on a large map, at rest and in use, and what comes of
//! it: a digest of the World, for one build against another.
//!
//! `cargo test --release -p fio-sim --test tick_at_rest -- --include-ignored --nocapture`

use fio_sim::input::{Keys, TickInput};
use fio_sim::PlaySession;
use fio_world::World;
use std::time::Instant;

mod big_map;
use big_map::{big_world, lifts, office};

/// The middle of `rounds` times `n` ticks, microseconds a tick.
fn middle(rounds: usize, n: u32, mut tick: impl FnMut()) -> (f64, f64, f64) {
    let mut took: Vec<f64> = (0..rounds)
        .map(|_| {
            let from = Instant::now();
            (0..n).for_each(|_| tick());
            from.elapsed().as_secs_f64() * 1e6 / f64::from(n)
        })
        .collect();
    took.sort_by(f64::total_cmp);
    (took[rounds / 2], took[0], took[rounds - 1])
}

#[test]
#[ignore]
fn a_tick_at_rest() {
    println!("us a tick, the middle (least, most) of 15 x 240 ticks");
    for (name, mut w) in [
        ("Big World", big_world(5)),
        ("Big World, twice", big_world(10)),
        ("Office_1970s", office(0)),
        ("Office_1970s, twice", office(1)),
    ] {
        let mut s = PlaySession::start(&mut w).unwrap();
        // What it takes to draw what moves between ticks (`fio_sim::motion`):
        // where everything is is taken in once, at the first of them.
        let mut motion = |s: &mut PlaySession, ticks: u32| {
            fio_prof::set_enabled(true);
            let _ = fio_prof::take();
            (0..ticks).for_each(|_| s.tick_on(&mut w));
            let spans = fio_prof::take().into_iter().flat_map(|t| t.spans);
            let of = spans.filter(|s| s.name == "motion");
            fio_prof::set_enabled(false);
            of.map(|s| s.end_ns - s.start_ns).sum::<u64>() as f64 * 1e-3 / f64::from(ticks)
        };
        let first = motion(&mut s, 1);
        let _ = motion(&mut s, 600);
        let rest = motion(&mut s, 240);
        let (mid, least, most) = middle(15, 240, || s.tick_on(&mut w));
        println!(
            "{name:<24} {mid:>8.2} ({least:.2}, {most:.2}); of it motion {rest:.2}, in the first tick {first:.1}"
        );
        s.stop(&mut w);
    }
}

/// The player's own stage of the tick, walking to and fro and standing.
#[test]
#[ignore]
fn a_player_among_movers() {
    println!("us a tick in the stage \"player\", the middle (least, most) of 15 x 240 ticks");
    let maps = [8, 100, 1000, 5000].map(|n| (format!("{n} movers"), lifts(n)));
    let office = ("Office_1970s".to_string(), office(0));
    for (name, mut w) in maps.into_iter().chain([office]) {
        let mut s = PlaySession::start(&mut w).unwrap();
        (0..600).for_each(|_| s.tick_on(&mut w));
        for keys in [Keys::default(), Keys::W] {
            let mut took: Vec<f64> = (0..15)
                .map(|_| {
                    fio_prof::take();
                    fio_prof::set_enabled(true);
                    for t in 0..240 {
                        // Back the way it came, each half second.
                        let turn = if t % 30 == 0 { 1.0 } else { 0.0 };
                        s.players[0].body.angle += turn * std::f64::consts::PI;
                        let input = TickInput {
                            keys,
                            ..TickInput::default()
                        };
                        s.step(&mut w, &input);
                    }
                    fio_prof::set_enabled(false);
                    let threads = fio_prof::take();
                    let spans = threads.iter().flat_map(|t| &t.spans);
                    let own = spans.filter(|s| s.name == "player");
                    own.map(|s| (s.end_ns - s.start_ns) as f64).sum::<f64>() / 240e3
                })
                .collect();
            took.sort_by(f64::total_cmp);
            let how = if keys == Keys::W {
                "walking"
            } else {
                "standing"
            };
            println!(
                "{name:<14} {how:<9} {:>8.2} ({:.2}, {:.2})",
                took[7], took[0], took[14]
            );
        }
        s.stop(&mut w);
    }
}

/// Ticks at rest and nothing else, for a profiler that counts instructions
/// (`tests/bench/loops_that_grow.sh`); `FIO_REST` names the map. With `FIO_COMES`
/// a light comes or goes before each, and nothing else changes.
#[inline(never)]
#[no_mangle]
fn fio_ticks_at_rest(s: &mut PlaySession, w: &mut World, comes: bool) {
    let mut lit = None;
    for _ in 0..60 {
        if comes {
            lit = come_or_go(w, lit);
        }
        s.tick_on(w);
    }
}

/// A light beside the start, or the one there taken away.
fn come_or_go(w: &mut World, lit: Option<fio_world::Handle>) -> Option<fio_world::Handle> {
    if let Some(h) = lit {
        w.remove_thing(h);
        return None;
    }
    let rec = r#"{"type":"light","pos":[0,90,0],"properties":{"name":"flash","radius":64}}"#;
    let rec = fio_json::parse(rec).unwrap();
    Some(w.add_thing_record(rec.as_object().unwrap()))
}

#[test]
#[ignore]
fn counted_by_a_profiler() {
    let mut w = match std::env::var("FIO_REST").as_deref() {
        Ok("big") => big_world(5),
        Ok("bigger") => big_world(10),
        Ok("office") => office(0),
        Ok("offices") => office(1),
        _ => return,
    };
    fio_par::with_threads(1, || {
        let mut s = PlaySession::start(&mut w).unwrap();
        (0..600).for_each(|_| s.tick_on(&mut w));
        let comes = std::env::var_os("FIO_COMES").is_some();
        fio_ticks_at_rest(&mut s, &mut w, comes);
        s.stop(&mut w);
    });
}

/// What `FIO_ACTION` plays, in this order: a profile is made of each.
const ACTIONS: [&str; 5] = ["shots", "doors", "cells", "fight", "blasts"];

/// 60 ticks in which `what` goes on beside the player, the same on a map and
/// on one with twice as much in it.
#[inline(never)]
#[no_mangle]
fn fio_ticks_in_action(s: &mut PlaySession, w: &mut World, what: &str, home: [f32; 3]) {
    for t in 0..60u32 {
        s.players.vitals.health = 100.0;
        let mut input = TickInput::default();
        match what {
            "shots" => input.shoot = t % 6 == 0,
            "blasts" if t % 10 == 0 => {
                s.fire_input(w, &format!("own_barrel{}", t / 10), "Explode", "");
            }
            "doors" if t % 30 == 0 => {
                s.fire_input(w, "own_door", if t == 0 { "Open" } else { "Close" }, "");
                s.fire_input(w, "own_lift", "Enable", "");
            }
            "cells" if t % 6 == 0 => {
                // To and fro over the edges of the grid's cells.
                s.players[0].body.pos.x = home[0] + 600.0 * (t / 6 % 2) as f32;
            }
            _ => {}
        }
        s.step(w, &input);
        s.step_monster_ai(w);
    }
}

/// What the actions are done to, about the start.
fn with_things_to_do(w: &mut World) -> [f32; 3] {
    let start = (0..w.things.len())
        .find(|&r| &*w.things.kind[r] == "playerstart")
        .expect("a start");
    let [x, y, z] = w.things.pos[start].to_array();
    let own = |rec: String| fio_json::parse(&rec).unwrap().as_object().unwrap().clone();
    for i in 0..6 {
        let at = [x + 500.0 + 80.0 * f64::from(i), y, z + 500.0];
        w.add_thing_record(&own(format!(
            r#"{{"type":"prop_physics","pos":{at:?},"properties":{{"type":"prop_physics","id":"own_barrel{i}","name":"own_barrel{i}","physics_enabled":true,"explosive":true,"burn_time":0.0,"collision_size":[32,32,32]}}}}"#
        )));
    }
    let at = [x, y + 40.0, z + 400.0];
    w.add_thing_record(&own(format!(
        r#"{{"type":"monster","pos":{at:?},"properties":{{"type":"monster","id":"own_foe","name":"own_foe","triggered":true,"health":100000,"sprite_width":128,"sprite_height":192}}}}"#
    )));
    for (name, dx, more) in [
        ("own_door", 300.0, r#""is_door":true"#),
        (
            "own_lift",
            -300.0,
            r#""is_mover":true,"speed":60,"distance":120"#,
        ),
    ] {
        let at = [x + dx, y + 60.0, z];
        w.add_brush(own(format!(
            r#"{{"id":"{name}","name":"{name}","pos":{at:?},"size":[64,64,8],{more}}}"#
        )));
    }
    [x as f32, y as f32, z as f32]
}

/// For the profiler too: what costs more on the larger map only while
/// something goes on (`tests/bench/loops_that_grow.sh`, with `FIO_ACTION` set).
#[test]
#[ignore]
fn counted_in_action() {
    let mut w = match std::env::var("FIO_ACTION").as_deref() {
        Ok("big") => big_world(5),
        Ok("bigger") => big_world(10),
        Ok("office") => office(0),
        Ok("offices") => office(1),
        _ => return,
    };
    let home = with_things_to_do(&mut w);
    fio_par::with_threads(1, || {
        let mut s = PlaySession::start(&mut w).unwrap();
        s.give_player(&mut w, 0, "gun1", 1).unwrap();
        s.give_player(&mut w, 0, "ammo", 100).unwrap();
        (0..600).for_each(|_| s.tick_on(&mut w));
        for what in ACTIONS {
            if what == "fight" {
                s.fire_input(&mut w, "own_foe", "Wake", "");
            }
            s.players[0].body.pos.x = home[0];
            (0..60).for_each(|_| s.tick_on(&mut w));
            let from = Instant::now();
            fio_ticks_in_action(&mut s, &mut w, what, home);
            let took = from.elapsed().as_secs_f64() * 1e6 / 60.0;
            // That it was done.
            let foe = w.things.names.iter().position(|n| &**n == "own_foe");
            let foe = foe.and_then(|r| w.things.props[r].get("awake"));
            let movers = &s.gameplay.state.movers;
            let far = |all: Vec<f64>| all.into_iter().fold(0.0, f64::max);
            println!(
                "{what:<8} {took:>8.2} us a tick; {} shots, {} barrels, doors {:.2}, movers {:.2}, foe awake {foe:?}",
                s.players[0].arms.shots,
                s.explosions.explosives(&w).len(),
                far(movers.doors.iter().map(|d| d.progress).collect()),
                far(movers.movers.iter().map(|m| m.progress).collect()),
            );
        }
        s.stop(&mut w);
    });
}

fn is_uuid(text: &str) -> bool {
    let dash = |i: usize| matches!(i, 8 | 13 | 18 | 23);
    let fits = |(i, b): (usize, u8)| {
        if dash(i) {
            b == b'-'
        } else {
            b.is_ascii_hexdigit()
        }
    };
    text.len() == 36 && text.bytes().enumerate().all(fits)
}

/// Everything that is written while playing: places, properties, tiers.
fn digest(w: &World) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut eat = |bytes: &[u8]| {
        for b in bytes {
            h = (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    let t = &w.things;
    for r in 0..t.len() {
        t.pos[r]
            .to_array()
            .iter()
            .for_each(|v| eat(&v.to_bits().to_le_bytes()));
        eat(&t.flags[r].to_le_bytes());
        eat(&[t.tier[r]]);
        // (A thing made in Play has its id, and a flame its seed from that,
        // at random.)
        for (key, value) in t.props[r].iter().filter(|(k, _)| *k != "effect_seed") {
            let made = value.as_str().is_some_and(is_uuid);
            eat(key.as_bytes());
            eat(if made {
                "made".into()
            } else {
                format!("{value:?}")
            }
            .as_bytes());
        }
    }
    for r in 0..w.brushes.len() {
        eat(&w.brushes.flags[r].to_le_bytes());
        eat(format!("{:?}", w.brushes.records[r]).as_bytes());
    }
    h
}

/// A minute in which all of it is set going, and the player goes to the far
/// monsters and back. (In a debug build every list the stages keep is held
/// against a rebuild as it goes.)
fn in_use(workers: usize) -> Vec<u64> {
    fio_par::with_threads(workers, || {
        let mut w = big_world(5);
        let mut s = PlaySession::start(&mut w).unwrap();
        let mut out = Vec::new();
        let told = |s: &mut PlaySession, w: &mut World, i: u32, wires: &[(&str, &str, &str)]| {
            for (name, input, parameter) in wires {
                s.fire_input(w, &format!("{name}{i}"), input, parameter);
            }
        };
        for tick in 0..3600u32 {
            let i = tick / 120 % 19;
            match tick % 120 {
                5 => told(
                    &mut s,
                    &mut w,
                    i,
                    &[
                        ("door", "Open", ""),
                        ("lift", "Enable", ""),
                        ("fan", "StartRotate", ""),
                        ("timer", "Enable", ""),
                        ("roamer", "StartPath", ""),
                    ],
                ),
                50 => told(
                    &mut s,
                    &mut w,
                    i,
                    &[
                        ("fan", "SetRotateSpeed", "200"),
                        ("lift", "Reverse", ""),
                        ("fire", "Explode", ""),
                        ("monster", "Wake", ""),
                    ],
                ),
                90 => told(
                    &mut s,
                    &mut w,
                    i,
                    &[
                        ("fan", "StopRotate", ""),
                        ("door", "Close", ""),
                        ("lift", "Disable", ""),
                        ("timer", "Disable", ""),
                        ("roamer", "StopPath", ""),
                        ("barrel", "Explode", ""),
                        ("monster", "Kill", ""),
                    ],
                ),
                _ => {}
            }
            // Among the far monsters, by the far lifts, and home.
            let there = match tick {
                900 => Some([-20000.0, 60.0, 300.0]),
                1800 => Some([-21000.0, 60.0, -9300.0]),
                2700 => Some([0.0, 60.0, 200.0]),
                _ => None,
            };
            if let Some([x, y, z]) = there {
                let p = &mut s.players[0].body.pos;
                (p.x, p.y, p.z) = (x, y, z);
            }
            let keys = if tick % 200 < 120 {
                Keys::W
            } else {
                Keys::default()
            };
            s.players.vitals.health = 100.0;
            s.step(
                &mut w,
                &TickInput {
                    keys,
                    mouse: (if tick % 90 < 45 { 4.0 } else { -3.0 }, 0.0),
                    shoot: tick % 70 == 9,
                    use_key: tick % 50 == 7,
                    ..TickInput::default()
                },
            );
            s.step_monster_ai(&mut w);
            if tick % 600 == 599 {
                out.push(digest(&w));
            }
        }
        s.stop(&mut w);
        out.push(digest(&w));
        out
    })
}

#[test]
fn what_comes_of_a_minute_in_use() {
    let one = in_use(1);
    println!("digests every ten seconds, and after Stop: {one:x?}");
    assert_eq!(one, in_use(4), "on four workers as on one");
}

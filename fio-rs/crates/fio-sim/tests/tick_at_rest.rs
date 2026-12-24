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
        (0..600).for_each(|_| s.tick_on(&mut w));
        let (mid, least, most) = middle(15, 240, || s.tick_on(&mut w));
        println!("{name:<24} {mid:>8.2} ({least:.2}, {most:.2})");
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
/// (`bench/loops_that_grow.sh`); `FIO_REST` names the map. With `FIO_COMES`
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
        eat(format!("{:?}", t.props[r]).as_bytes());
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

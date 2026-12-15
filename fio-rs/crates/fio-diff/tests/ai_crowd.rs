//! Monster crowds: MonsterTest with its one monster replaced by `n` awake
//! monsters on two teams, so every tick each looks for its nearest enemy,
//! falls, steps and shoots through the batched (dense) AI path.
//!
//! * `crowd_is_the_same_on_any_number_of_threads` (always runs): 200
//!   monsters, 120 ticks, with stages on 1 thread and on 4: every thing's
//!   record, the player and the monsters' table end bit-identical.
//! * `crowd_tick_cost` (ignored; `--ignored --nocapture`): the AI step's
//!   cost per tick for 16..1024 monsters, on 1 thread and on all cores.

use fio_diff::{load_world_doc, workspace_root};
use fio_json::{Map, Value};
use fio_sim::input::TickInput;
use fio_sim::PlaySession;
use fio_world::World;
use std::time::Instant;

/// MonsterTest with `n` monsters in a block (alternating teams).
fn crowd_doc(n: usize) -> Value {
    let bytes = std::fs::read(workspace_root().join("../maps/MonsterTest.json")).unwrap();
    let mut doc = fio_json::parse_bytes(&bytes).unwrap();
    let things = doc.as_object_mut().unwrap().get_mut("things").unwrap().as_array_mut().unwrap();
    let at = things
        .iter()
        .position(|t| t.get("type").and_then(Value::as_str) == Some("monster"))
        .unwrap();
    let base = things.remove(at);
    let cols = (n as f64).sqrt().ceil() as usize;
    let spacing = 700.0 / cols.max(1) as f64;
    for i in 0..n {
        let mut m = base.clone();
        let (cx, cz) = (i % cols, i / cols);
        let pos = [250.0 + cx as f64 * spacing, 160.0, -500.0 + cz as f64 * spacing * 2.0];
        let o = m.as_object_mut().unwrap();
        o.insert("pos", Value::vec3(pos));
        let p = o.get_mut("properties").unwrap().as_object_mut().unwrap();
        p.insert("name", Value::Str(format!("Crowd_{i}")));
        p.insert("id", Value::Str(format!("00000000-0000-4000-8000-{i:012}")));
        p.insert("team", Value::Str(if i % 2 == 0 { "red" } else { "blue" }.into()));
        p.insert("health", Value::Int(100));
        p.insert("patrol", Value::Bool(false));
        p.insert("awake", Value::Bool(true));
        p.insert("monster_id", Value::Int(i as i64));
        things.push(m);
    }
    doc
}

fn input(i: u64) -> TickInput {
    TickInput { mouse: (if i % 60 < 30 { 2.0 } else { -2.0 }, 0.0), ..Default::default() }
}

/// Every thing's record, as the session left it.
fn things(w: &World) -> Vec<Map> {
    w.things.props.clone()
}

fn run(n: usize, ticks: u64) -> (Vec<Map>, Vec<[f64; 3]>, f64) {
    let mut w = load_world_doc(&crowd_doc(n)).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    for i in 0..ticks {
        s.step(&mut w, &input(i));
        s.step_monster_ai(&mut w);
    }
    let pos = w.things.pos.iter().map(|p| [p.x, p.y, p.z]).collect();
    (things(&w), pos, s.player_health())
}

#[test]
fn crowd_is_the_same_on_any_number_of_threads() {
    let one = fio_par::with_threads(1, || run(200, 120));
    let four = fio_par::with_threads(4, || run(200, 120));
    assert_eq!(one.0.len(), four.0.len());
    for (a, b) in one.0.iter().zip(&four.0) {
        assert_eq!(a, b);
    }
    for (a, b) in one.1.iter().zip(&four.1) {
        assert_eq!(a.map(f64::to_bits), b.map(f64::to_bits));
    }
    assert_eq!(one.2.to_bits(), four.2.to_bits());
}

#[test]
#[ignore]
fn crowd_tick_cost() {
    // The mean AI step over a run, best of three runs per thread count
    // (taken in turn, so load from elsewhere hits both alike).
    println!("{:>6} {:>12} {:>12} {:>8}  (AI ms per AI tick; {} threads)", "n", "1 thread", "all", "speedup", fio_par::threads());
    for n in [16usize, 64, 256, 512, 1024, 2048] {
        let mut cost = [f64::INFINITY; 2];
        for _ in 0..3 {
            for (k, threads) in [1usize, fio_par::threads()].into_iter().enumerate() {
                let mean = fio_par::with_threads(threads, || {
                    let mut w = load_world_doc(&crowd_doc(n)).unwrap();
                    let mut s = PlaySession::start(&mut w).unwrap();
                    let (mut total, mut steps) = (0.0, 0);
                    for i in 0..160u64 {
                        s.step(&mut w, &input(i));
                        let t = Instant::now();
                        s.step_monster_ai(&mut w);
                        // The AI runs on alternate ticks: those are its steps.
                        if i >= 40 && i % 2 == 0 {
                            total += t.elapsed().as_secs_f64() * 1000.0;
                            steps += 1;
                        }
                    }
                    total / steps as f64
                });
                cost[k] = cost[k].min(mean);
            }
        }
        println!("{:>6} {:>12.3} {:>12.3} {:>7.2}x", n, cost[0], cost[1], cost[0] / cost[1]);
    }
}

/// 1024 monsters for 60 ticks, for a profiler
/// (`valgrind --tool=callgrind --toggle-collect='*step_monster_ai*'`).
#[test]
#[ignore]
fn crowd_1024_for_a_profiler() {
    let mut w = load_world_doc(&crowd_doc(1024)).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    for i in 0..60u64 {
        s.step(&mut w, &input(i));
        s.step_monster_ai(&mut w);
    }
}

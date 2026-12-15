//! Where Play's time goes, per map (Rust only; not a comparison with
//! Python). Ignored by default: run with
//! `cargo test --release -p fio-diff --test tick_cost -- --ignored --nocapture`.
//!
//! Each shipped map runs 600 ticks with the player walking and turning;
//! printed: mean and worst tick, and the share of the monster AI step.

use fio_diff::{load_world, workspace_root};
use fio_sim::session::Held;
use fio_sim::PlaySession;
use std::time::Instant;

#[test]
#[ignore]
fn tick_cost_per_map() {
    let dir = workspace_root().join("../maps");
    let mut maps: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    maps.sort();
    println!(
        "{:<40} {:>7} {:>9} {:>9} {:>6} {:>7} {:>10}",
        "map", "things", "mean ms", "worst ms", "at", ">1 ms", "ai ms/tick"
    );
    for map in maps {
        let Ok(mut w) = load_world(&map) else { continue };
        let Some(mut s) = PlaySession::start(&mut w) else { continue };
        let (mut total, mut worst, mut ai) = (0.0f64, 0.0f64, 0.0f64);
        let mut worst_at = 0;
        let mut slow = 0;
        let n = 600;
        for i in 0..n {
            let held = Held { forward: i % 120 < 90, left: i % 200 > 150, ..Default::default() };
            let input = fio_sim::input::TickInput {
                keys: held.to_keys(),
                mouse: (if i % 60 < 30 { 3.0 } else { -3.0 }, 0.0),
                ..Default::default()
            };
            // `tick` = the logic tick, then the AI step (every other tick).
            let t0 = Instant::now();
            s.step(&mut w, &input);
            let t1 = Instant::now();
            s.step_monster_ai(&mut w);
            let t2 = Instant::now();
            let dt = (t2 - t0).as_secs_f64() * 1000.0;
            total += dt;
            if dt > worst {
                worst = dt;
                worst_at = i;
            }
            slow += usize::from(dt > 1.0);
            ai += (t2 - t1).as_secs_f64() * 1000.0;
        }
        let name = map.file_stem().unwrap().to_string_lossy().to_string();
        println!(
            "{:<40} {:>7} {:>9.4} {:>9.3} {:>6} {:>7} {:>10.4}",
            name,
            w.things.len(),
            total / n as f64,
            worst,
            worst_at,
            slow,
            ai / n as f64
        );
        s.stop(&mut w);
    }
}

/// Office_1970s to just past its biggest streaming tick (for a profiler).
#[test]
#[ignore]
fn office_streaming_spike() {
    let map = workspace_root().join("../maps/Office_1970s.json");
    let mut w = load_world(&map).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    for i in 0..183 {
        let held = Held { forward: i % 120 < 90, left: i % 200 > 150, ..Default::default() };
        let input = fio_sim::input::TickInput {
            keys: held.to_keys(),
            mouse: (if i % 60 < 30 { 3.0 } else { -3.0 }, 0.0),
            ..Default::default()
        };
        s.step(&mut w, &input);
        s.step_monster_ai(&mut w);
    }
}

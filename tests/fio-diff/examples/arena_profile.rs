//! Play a monster arena headless, for profilers:
//! `cargo run --release -p fio-diff --example arena_profile -- 8x128 120 [threads]`.
//! Prints the mean cost of the play step and the AI step.

use fio_diff::{load_world, workspace_root};
use fio_sim::input::TickInput;
use fio_sim::PlaySession;
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let name = args.next().unwrap_or_else(|| "8x128".into());
    let ticks: u64 = args.next().and_then(|t| t.parse().ok()).unwrap_or(120);
    let threads: usize = args.next().and_then(|t| t.parse().ok()).unwrap_or_else(fio_par::threads);
    fio_par::with_threads(threads, || run(&name, ticks));
}

fn run(name: &str, ticks: u64) {
    let path = workspace_root().join(format!("tests/diff/maps/Monster_Arena_{name}.json"));
    let mut w = load_world(&path).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    let (mut play, mut ai) = (0.0, 0.0);
    for _ in 0..ticks {
        let t = Instant::now();
        s.step(&mut w, &TickInput::default());
        let m = Instant::now();
        s.step_monster_ai(&mut w);
        play += (m - t).as_secs_f64();
        ai += m.elapsed().as_secs_f64();
    }
    let n = ticks as f64;
    println!("{name}: {ticks} ticks, {} threads, play step {:.3} ms, AI step {:.3} ms", fio_par::threads(), play * 1000.0 / n, ai * 1000.0 / n);
}

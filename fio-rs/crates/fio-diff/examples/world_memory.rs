//! What a map costs in Play, in memory and in time.
//!
//!     cargo run --release -p fio-diff --example world_memory -- MAP.json parts
//!     cargo run --release -p fio-diff --example world_memory -- MAP.json memory
//!     cargo run --release -p fio-diff --example world_memory -- MAP.json disk
//!
//! `parts`: the heap held after each step of opening the map and starting
//! Play, then given back piece by piece. `memory` and `disk`: the same Play
//! with the world kept in memory or streamed from the disk: F5, a tour of
//! many cells, a save, a load, Stop.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Instant;

use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_sim::streaming::page_store::StoreOptions;
use fio_sim::streaming::paging::PagingOptions;
use fio_world::World;

struct Counted;
static HELD: AtomicIsize = AtomicIsize::new(0);

unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        HELD.fetch_add(l.size() as isize, Ordering::Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        HELD.fetch_sub(l.size() as isize, Ordering::Relaxed);
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        HELD.fetch_add(n as isize - l.size() as isize, Ordering::Relaxed);
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static ALLOC: Counted = Counted;

fn rss() -> f64 {
    let text = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = text.lines().find(|l| l.starts_with("VmRSS"));
    line.and_then(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok())
        .unwrap_or(0.0)
        / 1024.0
}

struct Steps(isize);
impl Steps {
    fn say(&mut self, what: &str) {
        let now = HELD.load(Ordering::Relaxed);
        println!(
            "{what:32} {:+9.2} MB  held {:8.2}  rss {:8.1}",
            (now - self.0) as f64 / 1048576.0,
            now as f64 / 1048576.0,
            rss()
        );
        self.0 = now;
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let path = args.get(1).expect("a map");
    match args.get(2).map(String::as_str) {
        Some("disk") => play(path, true),
        Some("memory") => play(path, false),
        _ => parts(path),
    }
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// Ticks from `from` on, the player carried round the map at `speed`.
fn tour(
    p: &mut PlaySession,
    w: &mut World,
    path: &[[f64; 3]],
    speed: f64,
    real_time: bool,
) -> Vec<(f64, bool)> {
    let mut out = Vec::new();
    let cells = |p: &PlaySession| p.streaming.as_ref().map(|s| s.cells.active_cells().clone());
    let mut was = cells(p);
    for leg in path.windows(2) {
        let d = ((leg[1][0] - leg[0][0]).powi(2) + (leg[1][2] - leg[0][2]).powi(2)).sqrt();
        let n = (d / speed * 60.0).max(1.0) as usize;
        for i in 0..n {
            let f = i as f64 / n as f64;
            let at = |k: usize| (leg[0][k] + (leg[1][k] - leg[0][k]) * f) as f32;
            p.players.body.pos = [at(0), at(1), at(2)].into();
            let t = Instant::now();
            p.step(w, &TickInput::trace_play(1));
            p.step_monster_ai(w);
            let took = ms(t);
            let now = cells(p);
            out.push((took, now != was));
            was = now;
            if real_time && took < 16.6 {
                std::thread::sleep(std::time::Duration::from_secs_f64((16.6 - took) / 1000.0));
            }
        }
    }
    out
}

fn say_ticks(what: &str, ticks: &[(f64, bool)]) {
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len().max(1) as f64;
    let all: Vec<f64> = ticks.iter().map(|t| t.0).collect();
    let mut crossing: Vec<f64> = ticks.iter().filter(|t| t.1).map(|t| t.0).collect();
    crossing.sort_by(f64::total_cmp);
    let at = |q: f64| crossing[((crossing.len() - 1) as f64 * q) as usize];
    println!(
        "{what}: {} ticks, mean {:.2} ms, worst {:.2} ms; {} crossings, mean {:.2}, median {:.2}, 99% {:.2}, worst {:.2} ms",
        all.len(),
        mean(&all),
        all.iter().copied().fold(0.0, f64::max),
        crossing.len(),
        mean(&crossing),
        at(0.5),
        at(0.99),
        at(1.0),
    );
}

fn play(path: &str, disk: bool) {
    let mut s = Steps(HELD.load(Ordering::Relaxed));
    let mut w = fio_diff::load_world(path.as_ref()).expect("loads");
    s.say("World");
    let root = fio_diff::workspace_root().join("..");
    let mut prep = fio_physics::grid_prep::BrushPrep::new();
    prep.refresh(&mut w);
    let options = PagingOptions {
        store: StoreOptions {
            dir: std::env::temp_dir().join("fio-world-memory"),
            ..Default::default()
        },
        map: Some(path.into()),
    };
    let mut session = None;
    for i in 1..=4 {
        let t = Instant::now();
        let mut p = PlaySession::start_prepared(&mut w, &root, &mut prep).expect("Play starts");
        let start = ms(t);
        if disk {
            assert!(p.stream_from_disk(&w, &options));
        }
        println!(
            "F5 #{i}: {start:.1} ms, disk streaming {:.1} ms more",
            ms(t) - start
        );
        if i < 4 {
            (0..30).for_each(|_| p.step(&mut w, &TickInput::default()));
            let t = Instant::now();
            prep = p.stop(&mut w).expect("the prep");
            println!("Stop #{i}: {:.1} ms", ms(t));
        } else {
            session = Some(p);
        }
    }
    let mut p = session.unwrap();
    s.say("Play");
    let from = p.players.body.pos;
    let home = [from.x as f64, from.y as f64, from.z as f64];
    let idle = |p: &mut PlaySession, w: &mut World, n: usize| {
        for _ in 0..n {
            tour(p, w, &[home, home], 1.0, true);
        }
    };
    let first = tour(
        &mut p,
        &mut w,
        &[home, [home[0] + 1.0, home[1], home[2]]],
        0.2,
        true,
    );
    let worst = first.iter().map(|t| t.0).fold(0.0, f64::max);
    let mean = first.iter().map(|t| t.0).sum::<f64>() / first.len() as f64;
    println!(
        "the first {} ticks, standing: mean {mean:.2} ms, worst {worst:.2} ms",
        first.len()
    );
    let mut long: Vec<(usize, f64)> = first.iter().map(|t| t.0).enumerate().collect();
    long.sort_by(|a, b| b.1.total_cmp(&a.1));
    println!("  the longest (tick, ms): {:.1?}", &long[..8]);
    s.say("five seconds of Play");
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for q in &w.brushes.pos {
        lo = [lo[0].min(q.x), lo[1].min(q.z)];
        hi = [hi[0].max(q.x), hi[1].max(q.z)];
    }
    // At most ten thousand units a side, about the middle.
    for a in 0..2 {
        let (mid, half) = ((lo[a] + hi[a]) / 2.0, ((hi[a] - lo[a]) / 2.0).min(5000.0));
        (lo[a], hi[a]) = (mid - half, mid + half);
    }
    let y = home[1] + 60.0;
    let corners = [
        home,
        [lo[0], y, lo[1]],
        [hi[0], y, lo[1]],
        [hi[0], y, hi[1]],
        [lo[0], y, hi[1]],
        home,
    ];
    let ticks = tour(&mut p, &mut w, &corners, 1200.0, true);
    say_ticks("a tour at 1200 units a second", &ticks);
    if let Some(c) = p.paging(&w) {
        println!("{c:?}");
    }
    s.say("the tour");
    let t = Instant::now();
    p.changes_here(&mut w);
    let (full, base, identity) = p.capture_cells(&w, "m.json", "2026-12-22T10:00:00");
    let held_up = ms(t);
    let save = fio_format::savegame::bigworld_save(full, &base, identity);
    println!("save: Play held {held_up:.1} ms, {:.1} ms in all", ms(t));
    idle(&mut p, &mut w, 60);
    let plan = fio_format::savegame::plan(save, None, "m.json", false).expect("accepted");
    let t = Instant::now();
    p.restore_save(&mut w, plan);
    println!("load: {:.1} ms", ms(t));
    idle(&mut p, &mut w, 200);
    s.say("after the load");
    let t = Instant::now();
    p.stop(&mut w);
    println!("Stop: {:.1} ms", ms(t));
    s.say("stopped");
}

fn parts(path: &str) {
    let mut s = Steps(HELD.load(Ordering::Relaxed));
    let mut w = fio_diff::load_world(std::path::Path::new(path)).expect("loads");
    s.say("World");
    let mut p = PlaySession::start(&mut w).expect("starts");
    s.say("PlaySession");
    p.step(&mut w, &TickInput::trace_play(1));
    s.say("one tick");
    drop(std::mem::take(p.write_log_mut()));
    s.say("- write log");
    drop(std::mem::take(p.entity_index_mut()));
    s.say("- entity index");
    drop(std::mem::take(&mut p.props));
    s.say("- props (Soma)");
    drop(p.streaming.take());
    s.say("- streaming");
    drop(p.grid.take_prep());
    s.say("- grid prep");
    p.grid = fio_physics::grid::SpatialGrid::new();
    s.say("- grid");
    drop(p);
    s.say("- rest of the session");
    w.brushes.records = Vec::new();
    s.say("- brush records");
    w.things.props = Vec::new();
    w.things.shape = Vec::new();
    w.things.io = Vec::new();
    s.say("- thing records");
    drop(w);
    s.say("- World's columns");
}

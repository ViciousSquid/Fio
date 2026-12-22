//! What a map costs in memory, system by system: the heap held after each
//! step of opening it and starting Play, then given back piece by piece.
//!
//!     cargo run --release -p fio-diff --example world_memory -- MAP.json

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};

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
    let path = std::env::args().nth(1).expect("a map");
    let mut s = Steps(HELD.load(Ordering::Relaxed));
    let mut w = fio_diff::load_world(std::path::Path::new(&path)).expect("loads");
    s.say("World");
    let mut p = fio_sim::session::PlaySession::start(&mut w).expect("starts");
    s.say("PlaySession");
    p.step(&mut w, &fio_sim::input::TickInput::trace_play(1));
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

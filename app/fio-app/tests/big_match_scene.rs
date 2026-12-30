//! What one machine draws in a match in a Big World (`Scene::sync_bubble`):
//! what it would draw if its player were there alone, whatever is live round
//! the others; and what that saves (`cost`, ignored: run with
//! `cargo test --release -p fio-app --test big_match_scene -- --ignored --nocapture`).

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Instant;

use fio_app::scene::Scene;
use fio_json::Value;
use fio_sim::session::{Held, PlaySession, TICK_DT};
use fio_sim::streaming::page_store::StoreOptions;
use fio_sim::streaming::paging::PagingOptions;
use fio_sim::together::{digest, SeatInput};
use fio_sim::together_link::Lead;
use fio_world::World;

#[path = "../../../engine/fio-sim/tests/big_map/mod.rs"]
mod big_map;

/// The heap, counted.
struct Counted;
static HEAP: AtomicIsize = AtomicIsize::new(0);

unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        HEAP.fetch_add(l.size() as isize, Ordering::Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        HEAP.fetch_sub(l.size() as isize, Ordering::Relaxed);
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        HEAP.fetch_add(n as isize - l.size() as isize, Ordering::Relaxed);
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static ALLOC: Counted = Counted;

fn heap() -> f64 {
    HEAP.load(Ordering::Relaxed) as f64 / 1048576.0
}

/// A long floor with a pillar, a lamp, a pane of glass, a loose box and a
/// monster every 500 units.
fn level() -> Value {
    let mut brushes = vec![r#"{"id":"floor","pos":[0,-8,0],"size":[24000,16,1024]}"#.to_string()];
    let mut things = vec![
        r#"{"type":"playerstart","pos":[0,48,0],"properties":{"id":"start","name":"start","primary":true}}"#.to_string(),
        r#"{"type":"bigworldsettings","pos":[0,32,0],"properties":{"id":"bw","name":"bw","enabled":true,"activation_radius":2048.0,"deactivation_radius":2304.0}}"#.into(),
    ];
    for n in 0..44 {
        let x = n * 500 - 10750;
        brushes.push(format!(
            r#"{{"id":"b{n}","pos":[{x},64,200],"size":[64,128,64]}}"#
        ));
        brushes.push(format!(
            r#"{{"id":"g{n}","pos":[{x},64,300],"size":[128,128,8],"shader":"glass"}}"#
        ));
        things.push(format!(r#"{{"type":"light","pos":[{x},200,-100],"properties":{{"id":"l{n}","name":"l{n}","radius":300}}}}"#));
        things.push(format!(r#"{{"type":"prop_physics","pos":[{x},16,-200],"properties":{{"id":"p{n}","name":"p{n}","physics_enabled":true,"collision_size":[32,32,32]}}}}"#));
        things.push(format!(r#"{{"type":"monster","pos":[{x},64,-300],"properties":{{"id":"m{n}","name":"m{n}","triggered":true,"health":60}}}}"#));
    }
    let doc = format!(
        r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#,
        brushes.join(","),
        things.join(",")
    );
    fio_json::parse(&doc).unwrap()
}

/// `players` of them on this machine's side of a match, whose is the first.
fn play(players: usize) -> (World, PlaySession, Lead) {
    let mut w = World::from_level(&level()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    while s.players.len() < players {
        s.add_player(&w).unwrap();
    }
    s.share(0, [7; 16]);
    let machines = [None, Some(9)];
    (w, s, Lead::new(1, &machines[..players]))
}

fn tick(w: &mut World, s: &mut PlaySession, lead: &mut Lead) {
    let frame = lead.make(&SeatInput::default());
    s.together.as_mut().unwrap().push(frame);
    assert_eq!(s.advance(w, TICK_DT * 1.0001, Held::default()), 1);
}

fn put(s: &mut PlaySession, place: usize, x: f32) {
    s.players[place].body.pos = [x, 48.0, 0.0].into();
}

/// What the scene shows: brushes drawn, lamps, things not hidden, and what is
/// left out of glass, sprites and models.
fn shows(
    scene: &mut Scene,
    w: &mut World,
    s: &PlaySession,
    own: bool,
) -> (usize, usize, Vec<String>) {
    let eye = s.view().eye.pos;
    scene.sync_bubble(Some(s).filter(|_| own), eye);
    scene.sync(w, &[]);
    scene.sync_entities(w, Some(s), eye);
    let t = &w.things;
    let mut all: Vec<String> = (0..t.len())
        .filter(|&r| {
            let row = scene.entities.row(t.handle(r));
            row.is_some_and(|row| !scene.entities.hidden(row))
        })
        .map(|r| t.ids[r].to_string())
        .collect();
    all.sort();
    (scene.brushes_drawn(), scene.lights.len(), all)
}

#[test]
fn it_draws_what_a_player_alone_would_see() {
    let (mut w, mut s, mut lead) = play(2);
    let (mut w1, mut s1, mut lead1) = play(1);
    let (mut own, mut alone, mut every) = (Scene::new(), Scene::new(), Scene::new());
    // (One world that nobody draws.)
    let (mut w2, mut s2, mut lead2) = play(2);
    let mut less = 0;
    // They stand together, go apart, come back, and pass each other.
    let ways = [
        [0, 0],
        [2000, -2000],
        [5000, -5000],
        [8000, -8000],
        [1500, -1500],
        [0, 0],
        [-9000, 9000],
        [-9000, -8000],
    ];
    for (n, [a, b]) in ways.into_iter().enumerate() {
        put(&mut s, 0, a as f32);
        put(&mut s, 1, b as f32);
        put(&mut s1, 0, a as f32);
        put(&mut s2, 0, a as f32);
        put(&mut s2, 1, b as f32);
        for _ in 0..3 {
            tick(&mut w, &mut s, &mut lead);
            tick(&mut w1, &mut s1, &mut lead1);
            tick(&mut w2, &mut s2, &mut lead2);
            let mine = shows(&mut own, &mut w, &s, true);
            let lone = shows(&mut alone, &mut w1, &s1, true);
            assert_eq!(mine, lone, "way {n}");
            let all = shows(&mut every, &mut w, &s, false);
            less += usize::from(all.0 > mine.0 && all.1 > mine.1 && all.2.len() > mine.2.len());
            assert_eq!(digest(&s, &w), digest(&s2, &w2), "looking changes nothing");
            assert_eq!(w.things.flags, w2.things.flags);
            assert_eq!(w.brushes.flags, w2.brushes.flags);
        }
    }
    assert!(less >= 9, "{less}");
    // The match is over: all that is live is drawn again.
    s.together = None;
    let after = shows(&mut own, &mut w, &s, true);
    assert_eq!(after, shows(&mut every, &mut w, &s, false));
    assert!(own.filtered.is_empty());
}

fn root() -> std::path::PathBuf {
    format!("{}/../..", env!("CARGO_MANIFEST_DIR")).into()
}

/// The Office of the 1970s three times, 30,000 units from each other: this
/// machine's player in the first, two others in the second and the third.
fn far_match(streams: bool, disk: bool) -> (World, PlaySession, Lead) {
    let mut w = big_map::with_copies("Office_1970s_unfinished", 2);
    let kinds = ["bigworld", "bigworldsettings"];
    let settings = (0..w.things.len()).find(|&r| kinds.contains(&&*w.things.kind[r]));
    let h = w
        .things
        .handle(settings.expect("the Office is a Big World"));
    w.set_thing_property(h, "enabled", Value::Bool(streams));
    w.set_thing_property(h, "disk_streaming", Value::Bool(disk));
    let mut s = PlaySession::start_in(&mut w, &root()).unwrap();
    let at = s.players[0].body.pos;
    for n in 1..3 {
        s.add_player(&w).unwrap();
        s.players[n].body.pos = [at.x + 30000.0 * n as f32, at.y, at.z].into();
    }
    s.share(0, [9; 16]);
    if disk {
        let options = PagingOptions {
            store: StoreOptions {
                dir: std::env::temp_dir().join("fio-big-match-cost"),
                ..Default::default()
            },
            map: None,
        };
        assert!(s.stream_from_disk(&w, &options));
    }
    (w, s, Lead::new(1, &[None, Some(9), Some(8)]))
}

#[test]
#[ignore]
fn cost() {
    println!(
        "{:<44} {:>8} {:>8} {:>8} {:>8} {:>8} {:>9} {:>9} {:>8} {:>8} {:>8} {:>8} {:>8}",
        "",
        "live br",
        "live th",
        "drawn",
        "lamps",
        "things",
        "world MB",
        "scene MB",
        "tick ms",
        "sync ms",
        "ent ms",
        "most ms",
        "away"
    );
    for (name, streams, disk, own) in [
        ("no Big World", false, false, false),
        ("Big World, all that is live drawn", true, false, false),
        ("Big World, own bubble drawn", true, false, true),
        ("Big World, own bubble, far cells on disk", true, true, true),
    ] {
        let from = heap();
        let (mut w, mut s, mut lead) = far_match(streams, disk);
        for _ in 0..600 {
            tick(&mut w, &mut s, &mut lead);
        }
        let end = Instant::now();
        while !s.paging_settled() && end.elapsed().as_secs() < 60 {
            tick(&mut w, &mut s, &mut lead);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let world = heap() - from;
        let mut scene = Scene::new();
        let eye = s.view().eye.pos;
        shows(&mut scene, &mut w, &s, own);
        let drawn = heap() - from - world;
        // Ten seconds, walking up and down.
        let (mut ticked, mut synced, mut placed, mut most) = (0.0, 0.0, 0.0, 0.0f64);
        for t in 0..600 {
            let mut does = SeatInput::default();
            does.input.move_z = [1.0, -1.0][t / 60 % 2];
            let frame = lead.make(&does);
            s.together.as_mut().unwrap().push(frame);
            let at = Instant::now();
            s.advance(&mut w, TICK_DT * 1.0001, Held::default());
            ticked += at.elapsed().as_secs_f64();
            let at = Instant::now();
            scene.sync_bubble(Some(&s).filter(|_| own), eye);
            scene.sync(&mut w, &[]);
            let took = at.elapsed().as_secs_f64();
            synced += took;
            most = most.max(took * 1000.0);
            let at = Instant::now();
            scene.sync_entities(&w, Some(&s), eye);
            placed += at.elapsed().as_secs_f64();
        }
        let ms = |s: f64| s * 1000.0 / 600.0;
        let shown = shows(&mut scene, &mut w, &s, own);
        let (b, t) = (&w.brushes, &w.things);
        println!(
            "{name:<44} {:>8} {:>8} {:>8} {:>8} {:>8} {world:>9.1} {drawn:>9.1} {:>8.3} {:>8.3} {:>8.3} {most:>8.3} {:>8}",
            (0..b.len()).filter(|&r| !b.is_parked(r)).count(),
            (0..t.len()).filter(|&r| !t.is_parked(r)).count(),
            shown.0,
            shown.1,
            shown.2.len(),
            ms(ticked),
            ms(synced),
            ms(placed),
            s.paging(&w).map_or(0, |p| p.away),
        );
    }
}

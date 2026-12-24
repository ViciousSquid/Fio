//! What the drawn scene's storage costs on the CPU (Rust only; not a
//! comparison with Python): what follows the World in Play frame by frame,
//! what each frame would upload, and what the view filters leave behind.
//! Ignored by default: run with
//! `cargo test --release -p fio-app --test scene_cost -- --ignored --nocapture`.
//! `FIO_MAP`: another map than Office_1970s; `FIO_FRAMES`: how many (1,200);
//! `FIO_DISK=1`: the far cells of a Big World are kept on the disk, as the
//! app keeps them; `FIO_HZ=144`: frames at that rate over the ticks, as the app
//! has them (else a tick a frame), with what moves drawn between ticks
//! (`fio_sim::motion`), or with `FIO_STEPS=1` from the last tick.

use fio_app::scene::{Scene, Uploads};
use fio_app::shadow_maps::CasterPool;
use fio_editor::Editor;
use fio_entities::EntityContext;
use fio_physics::MoverRuntime;
use fio_sim::input::{Keys, TickInput};
use fio_sim::streaming::page_store::StoreOptions;
use fio_sim::streaming::paging::PagingOptions;
use fio_sim::PlaySession;
use std::time::Instant;

fn map() -> std::path::PathBuf {
    let name = std::env::var("FIO_MAP").unwrap_or("Office_1970s".into());
    root().join(format!("maps/{name}.json"))
}

fn root() -> std::path::PathBuf {
    format!("{}/../../..", env!("CARGO_MANIFEST_DIR")).into()
}

fn open() -> Editor {
    Editor::open(
        &map(),
        fio_editor::default_registry(None),
        EntityContext::deterministic(),
    )
    .expect("open")
}

/// (elements held, elements retired) over every pool.
fn held(s: &Scene) -> (usize, usize) {
    s.pools
        .stats()
        .iter()
        .fold((0, 0), |a, r| (a.0 + r.1, a.1 + r.3))
}

/// (writes, bytes, whole pools) the next frame's upload is.
fn uploads(s: &mut Scene) -> (usize, usize, usize) {
    let mut out = (0, 0, 0);
    let mut take = |up: Uploads, len: usize, size: usize| match up {
        Uploads::None => {}
        Uploads::Full => {
            out = (out.0 + 1, out.1 + len * size, out.2 + 1);
        }
        Uploads::Ranges(r) => {
            out.0 += r.len();
            out.1 += r.iter().map(|r| r.len() * size).sum::<usize>();
        }
    };
    let p = &mut s.pools;
    take(p.tris.take_uploads(), p.tris.data.len(), 64);
    for f in &mut p.fills {
        take(f.take_uploads(), f.data.len(), 24);
    }
    for f in p.segs.iter_mut().chain(&mut p.overlay) {
        take(f.take_uploads(), f.data.len(), 36);
    }
    out
}

/// One column of the frames: "median / mean / p99 / worst".
fn spread(v: &mut [f64]) -> String {
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    v.sort_by(f64::total_cmp);
    format!(
        "{:9.3} {mean:9.3} {:9.3} {:9.3}",
        v[v.len() / 2],
        v[v.len() * 99 / 100],
        v[v.len() - 1]
    )
}

#[test]
#[ignore]
fn play_frames() {
    let mut ed = open();
    // The editor's scene, as it is when Play starts.
    let (mut scene, mut casters) = (Scene::new(), CasterPool::default());
    scene.sync(&mut ed.world, &[]);
    casters.sync_brushes(scene.shadow_casters());
    let _ = (uploads(&mut scene), casters.take_uploads());
    let mut session =
        PlaySession::start_prepared(&mut ed.world, &root(), &mut ed.grid_prep).expect("Play");
    if std::env::var_os("FIO_DISK").is_some() {
        let store = StoreOptions {
            dir: std::env::temp_dir().join("fio-scene-cost"),
            ..Default::default()
        };
        let on = session.stream_from_disk(&ed.world, &PagingOptions { store, map: None });
        println!("the far cells are on the disk: {on}");
    }
    let mut drawn = scene.generation;
    let stops: Vec<[f64; 3]> = ed.world.things.pos.iter().map(|p| p.to_array()).collect();
    let frames: usize = std::env::var("FIO_FRAMES").map_or(1200, |v| v.parse().unwrap());
    let rate = std::env::var("FIO_HZ")
        .ok()
        .map(|v| v.parse::<f64>().unwrap());
    let steps = std::env::var_os("FIO_STEPS").is_some();
    let (mut ticks, mut moving) = (0u64, 0usize);
    let names = [
        "ticks ms",
        "place ms",
        "scene sync ms",
        "brush poses ms",
        "entities ms",
        "casters ms",
        "brushes made",
        "writes",
        "KB written",
        "caster writes",
    ];
    let mut cols: Vec<Vec<f64>> = vec![Vec::new(); names.len()];
    let mut whole = 0;
    for t in 0..frames {
        // From one end of the map to the other, a stop every 80 ticks.
        if session.ticks / 80 != ticks / 80 || t == 0 {
            let p = stops[(session.ticks as usize / 80 * 37) % stops.len()];
            session.players.body.pos = p.map(|v| v as f32).into();
        }
        ticks = session.ticks;
        let mut at = Instant::now();
        if let Some(hz) = rate {
            let ahead = fio_sim::Held {
                forward: true,
                ..Default::default()
            };
            session.advance(&mut ed.world, 1.0 / hz, ahead);
        } else {
            let input = TickInput {
                keys: Keys::W,
                ..Default::default()
            };
            session.step(&mut ed.world, &input);
            session.step_monster_ai(&mut ed.world);
        }
        let mut lap = || {
            let ms = at.elapsed().as_secs_f64() * 1e3;
            at = Instant::now();
            ms
        };
        let ticked = lap();
        if !steps {
            session.place_things(&ed.world);
        }
        moving += session.motion.len();
        let placed = lap();
        scene.sync(&mut ed.world, &[]);
        let sync = lap();
        let runtime = session.drawn_runtime();
        scene.sync_brush_poses(&ed.world, Some(&runtime as &dyn MoverRuntime));
        let poses = lap();
        scene.sync_entities(&ed.world, Some(&session), stops[0]);
        let entities = lap();
        // (When the shadow pass does.)
        if std::mem::replace(&mut drawn, scene.generation) != scene.generation {
            casters.sync_brushes(scene.shadow_casters());
        }
        let shadows = lap();
        let made = scene.rebuilt_last;
        let (n, bytes, full) = uploads(&mut scene);
        let caster_writes = casters.take_uploads().map_or(0, |r| r.len());
        if t == 0 {
            println!(
                "the first frame: scene sync {sync:.2} ms, {made} brushes made, {} KB written",
                bytes / 1024
            );
            continue;
        }
        whole += full;
        let row = [
            ticked,
            placed,
            sync,
            poses,
            entities,
            shadows,
            made as f64,
            n as f64,
            bytes as f64 / 1024.0,
            caster_writes as f64,
        ];
        cols.iter_mut().zip(row).for_each(|(c, v)| c.push(v));
    }
    println!(
        "{} ({} brushes, {} things), {frames} frames; whole-pool uploads {whole}",
        map().display(),
        ed.world.brushes.len(),
        ed.world.things.len()
    );
    println!(
        "{:<16} {:>9} {:>9} {:>9} {:>9}",
        "a frame", "median", "mean", "p99", "worst"
    );
    for (name, c) in names.iter().zip(&mut cols) {
        println!("{name:<16} {}", spread(c));
    }
    println!(
        "{} ticks; {:.1} on their way a frame",
        session.ticks,
        moving as f64 / frames as f64
    );
    let (n, retired) = held(&scene);
    println!("pools: {n} elements, {retired} retired");
    let from = Instant::now();
    session.stop(&mut ed.world);
    let stopped = from.elapsed().as_secs_f64() * 1e3;
    let from = Instant::now();
    scene.sync(&mut ed.world, &[]);
    println!(
        "Stop {stopped:.2} ms; the frame after it: scene sync {:.2} ms, {} brushes made",
        from.elapsed().as_secs_f64() * 1e3,
        scene.rebuilt_last
    );
}

#[test]
#[ignore]
fn filters_put_on_and_off() {
    use fio_app::filters::group;
    let mut ed = open();
    let mut s = Scene::new();
    s.sync(&mut ed.world, &[]);
    let _ = uploads(&mut s);
    println!("{}: {:?} elements held, retired", map().display(), held(&s));
    for round in 1..=10 {
        let from = Instant::now();
        s.set_filter_mask(!(1 << group::TERRAIN));
        let off = from.elapsed().as_secs_f64() * 1e3;
        s.sync(&mut ed.world, &[]);
        let from = Instant::now();
        s.set_filter_mask(0);
        let on = from.elapsed().as_secs_f64() * 1e3;
        s.sync(&mut ed.world, &[]);
        let (n, bytes, _) = uploads(&mut s);
        println!("round {round}: {:?} held, retired; hidden in {off:.2} ms, shown in {on:.2} ms; {n} writes, {} KB", held(&s), bytes / 1024);
    }
}

#[test]
#[ignore]
fn what_holds_what() {
    let mut ed = open();
    let mut s = Scene::new();
    s.sync(&mut ed.world, &[]);
    println!(
        "{}: {} brushes, {} things",
        map().display(),
        ed.world.brushes.len(),
        ed.world.things.len()
    );
    for (name, n, bytes, _) in s.stats() {
        println!("{name:<24} {n:>9} {:>9.2} MB", bytes as f64 / 1048576.0);
    }
}

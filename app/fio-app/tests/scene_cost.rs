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
    format!("{}/../..", env!("CARGO_MANIFEST_DIR")).into()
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

/// What the next frame's upload is: every range a write, as they are marked;
/// and with those less than 1 KB apart written as one, which is what the
/// renderer does (`uploads::joined`).
#[derive(Clone, Default)]
struct Written {
    /// (writes, bytes) of each pool, in the order of [`POOLS`].
    each: [(usize, usize); POOLS.len()],
    joined: (usize, usize),
    whole: usize,
}

const POOLS: [&str; 6] = [
    "corners", "faces", "objects", "2D fills", "2D lines", "overlay",
];

impl Written {
    fn all(&self) -> (usize, usize) {
        let sum = |a: (usize, usize), b: &(usize, usize)| (a.0 + b.0, a.1 + b.1);
        self.each.iter().fold((0, 0), sum)
    }
}

fn uploads(s: &mut Scene) -> Written {
    let mut out = Written::default();
    let mut take = |pool: usize, up: Uploads, len: usize, size: usize| {
        let whole = 0..len;
        let ranges = match up {
            Uploads::None => return,
            Uploads::Full => {
                out.whole += 1;
                vec![whole]
            }
            Uploads::Ranges(r) => r,
        };
        let mut end = None;
        for r in ranges {
            out.each[pool].0 += 1;
            out.each[pool].1 += r.len() * size;
            let gap = end.map(|e| (r.start - e) * size).filter(|g| *g < 1024);
            out.joined.0 += usize::from(gap.is_none());
            out.joined.1 += gap.unwrap_or(0) + r.len() * size;
            end = Some(r.end);
        }
    };
    let p = &mut s.pools;
    take(0, p.tris.take_uploads(), p.tris.data.len(), 24);
    take(1, p.faces.take_uploads(), p.faces.data.len(), 32);
    take(2, p.objects.take_uploads(), p.objects.data.len(), 16);
    for f in &mut p.fills {
        take(3, f.take_uploads(), f.data.len(), 24);
    }
    for f in &mut p.segs {
        take(4, f.take_uploads(), f.data.len(), 36);
    }
    for f in &mut p.overlay {
        take(5, f.take_uploads(), f.data.len(), 36);
    }
    out
}

/// Corners the vertex shader is given: of every chunk with any to draw, and
/// of those in the player's view (`fio_app::cull`), 90 degrees up and down
/// and 16:9 across.
fn corners(s: &Scene, eye: &fio_sim::session::Eye) -> (f64, f64) {
    use fio_app::cull::{planes_of, visible, ChunkBounds};
    let mut chunks = ChunkBounds::default();
    chunks.update(s.pools.tables(), &[0..s.pools.tris.data.len()]);
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (e, f) = (eye.pos, eye.dir());
    let r = cross(f, [0.0, 1.0, 0.0]);
    let len = dot(r, r).sqrt().max(1e-9);
    let r = r.map(|v| v / len);
    let u = cross(r, f);
    let (near, far, aspect) = (1.0, 8192.0, 16.0 / 9.0);
    let b = far / (near - far);
    let rows = [
        [
            r[0] / aspect,
            r[1] / aspect,
            r[2] / aspect,
            -dot(r, e) / aspect,
        ],
        [u[0], u[1], u[2], -dot(u, e)],
        [-f[0] * b, -f[1] * b, -f[2] * b, dot(f, e) * b + near * b],
        [f[0], f[1], f[2], -dot(f, e)],
    ];
    let vp: [f32; 16] = std::array::from_fn(|i| rows[i % 4][i / 4] as f32);
    let (planes, at) = (
        planes_of(&vp),
        [e[0] as f32, e[1] as f32, e[2] as f32, far as f32],
    );
    chunks.rows.iter().fold((0.0, 0.0), |n, c| {
        let seen = if visible(c, &planes, at) { c[3] } else { 0.0 };
        (n.0 + f64::from(c[3]), n.1 + f64::from(seen))
    })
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
    let _ = (uploads(&mut scene), casters.solids.take_uploads());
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
    let (mut drawn, mut casters_seen) = (scene.generation, scene.caster_changes.version());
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
        "writes, joined",
        "KB, joined",
        "caster writes",
        "corners live",
        "corners in view",
    ];
    let mut cols: Vec<Vec<f64>> = vec![Vec::new(); names.len()];
    let mut whole = 0;
    let mut tables = [(0, 0); POOLS.len()];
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
            let changes = &scene.caster_changes;
            match changes.since(casters_seen) {
                Some(slots) => slots
                    .iter()
                    .for_each(|&slot| casters.sync_brush(slot, scene.shadow_caster(slot))),
                None => casters.sync_brushes(scene.shadow_casters()),
            }
            casters.tidy();
            casters_seen = changes.version();
        }
        let shadows = lap();
        let made = scene.rebuilt_last;
        let up = uploads(&mut scene);
        let (n, bytes) = up.all();
        let caster_writes = casters.solids.take_uploads().map_or(0, |r| r.len());
        if t == 0 {
            println!(
                "the first frame: scene sync {sync:.2} ms, {made} brushes made, {} KB written",
                bytes / 1024
            );
            continue;
        }
        whole += up.whole;
        for (sum, one) in tables.iter_mut().zip(up.each) {
            *sum = (sum.0 + one.0, sum.1 + one.1);
        }
        let (live, seen) = corners(&scene, &session.render_eye());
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
            up.joined.0 as f64,
            up.joined.1 as f64 / 1024.0,
            caster_writes as f64,
            live,
            seen,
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
    for (name, (n, bytes)) in POOLS.iter().zip(tables) {
        let mean = |v: usize| v as f64 / (frames - 1) as f64;
        println!(
            "{name:<16} writes {:.2}, KB {:.2} a frame",
            mean(n),
            mean(bytes) / 1024.0
        );
    }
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
        let (n, bytes) = uploads(&mut s).all();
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

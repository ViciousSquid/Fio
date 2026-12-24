//! A model file is parsed once for drawing, bounds and collision (Rust
//! only), and what reading them costs as the app opens a map and at the
//! first Play start. The measurements are ignored by default; one a process,
//! as each starts with nothing read:
//! `cargo test --release -p fio-app --test models_once -- --ignored --nocapture --exact NAME`.
//! `FIO_MAP`: another map than Office_1970s.

use fio_app::scene::Scene;
use fio_editor::Editor;
use fio_entities::EntityContext;
use fio_sim::assets::{Assets, Stamp};
use fio_sim::model_cache::{self, Want};
use fio_sim::model_file;
use std::collections::HashSet;
use std::path::PathBuf;
use std::time::Instant;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn status_mb(key: &str) -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines()
        .find(|l| l.starts_with(key))
        .and_then(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok())
        .map_or(0.0, |kb| kb / 1024.0)
}

/// This process's processor time so far, all threads, in ms.
fn cpu_ms() -> f64 {
    let mut ns = 0.0;
    for t in std::fs::read_dir("/proc/self/task")
        .into_iter()
        .flatten()
        .flatten()
    {
        let s = std::fs::read_to_string(t.path().join("schedstat")).unwrap_or_default();
        ns += s
            .split_whitespace()
            .next()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0);
    }
    ns / 1e6
}

/// Whether the background read-ahead (`model_cache::warm`) is still at it.
fn warming() -> bool {
    std::fs::read_dir("/proc/self/task")
        .into_iter()
        .flatten()
        .flatten()
        .any(|t| {
            std::fs::read_to_string(t.path().join("comm"))
                .is_ok_and(|c| c.trim() == "fio-model-warm")
        })
}

fn open_big() -> (Editor, PathBuf) {
    open(&std::env::var("FIO_MAP").unwrap_or("Office_1970s".into()))
}

fn open(name: &str) -> (Editor, PathBuf) {
    let root = PathBuf::from(format!("{}/../../..", env!("CARGO_MANIFEST_DIR")));
    let map = root.join(format!("maps/{name}.json"));
    let registry = fio_editor::default_registry(Some(&root));
    let ed = Editor::open(
        map.to_str().unwrap(),
        registry,
        EntityContext::deterministic(),
    );
    (ed.unwrap(), root)
}

/// A map opened as a script opens it, collision's read-ahead beside the
/// renderer's loader, or as a person does, after it; then F5. Each model file
/// is parsed once, whoever gets to it first, and none is held afterwards.
#[test]
fn each_model_is_parsed_once_and_none_is_held() {
    // (The cache is emptied before each.)
    parsed_once("Lift_1970s_Test", true);
    parsed_once("Email_Terminals_Test", false);
}

fn parsed_once(map: &str, at_once: bool) {
    let before = model_file::parsed_so_far();
    model_cache::clear();
    let (mut ed, root) = open(map);
    let mut scene = Scene::new();
    scene.sync(&mut ed.world, &ed.selection);
    let wants = Want::of_world(&ed.world);
    match at_once {
        true => model_cache::warm(root.clone(), wants.clone()),
        false => model_cache::want(&wants),
    }
    scene.models = Some(fio_app::models::Models::new(&root));
    scene.sync_entities(&ed.world, None, [0.0; 3]);
    let began = Instant::now();
    let until = |scene: &mut Scene, ed: &Editor, done: fn(&Scene) -> bool| {
        while !done(scene) {
            scene.sync_entities(&ed.world, None, [0.0; 3]);
            assert!(began.elapsed().as_secs() < 100, "{:?}", model_file::held());
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    };
    until(&mut scene, &ed, |s| {
        !s.models.as_ref().unwrap().cache.loading()
    });
    if !at_once {
        model_cache::warm(root.clone(), wants.clone());
    }
    // (F5 waits for what the read-ahead is still at.)
    let s = fio_sim::PlaySession::start_prepared(&mut ed.world, &root, &mut ed.grid_prep);
    s.unwrap().stop(&mut ed.world);
    until(&mut scene, &ed, |_| model_file::held() == (0, 0));

    let models = scene.models.as_ref().unwrap();
    let mut assets = Assets::new(&root);
    let mut stamps: HashSet<Stamp> = HashSet::new();
    let mut add = |path: &str| {
        let at = model_cache::resolved(&mut assets, path);
        stamps.extend(assets.stamp(&at));
        stamps.len()
    };
    let drawn = models.cache.paths().map(|(p, _)| add(p)).last().unwrap();
    let all = wants.iter().map(|w| add(&w.path)).last().unwrap();
    let parsed = model_file::parsed_so_far() - before;
    assert!(drawn > 5);
    assert!(
        (drawn..=all).contains(&parsed),
        "{parsed} of {drawn}..={all}"
    );
}

fn press_f5(ed: &mut Editor, root: &std::path::Path, what: &str) {
    let (t, cpu) = (Instant::now(), cpu_ms());
    let s = fio_sim::PlaySession::start_prepared(&mut ed.world, root, &mut ed.grid_prep);
    println!("{what}: {:.0} ms, cpu {:.0} ms", ms(t), cpu_ms() - cpu);
    s.unwrap().stop(&mut ed.world);
}

/// The editor opens the map: the models are drawn, then collision is read
/// ahead (`App::load_rest`); then F5.
#[test]
#[ignore]
fn open_in_the_editor_then_play() {
    let (mut ed, root) = open_big();
    let mut scene = Scene::new();
    scene.sync(&mut ed.world, &ed.selection);
    ed.refresh_grid_prep();
    // The peak from here on.
    let _ = std::fs::write("/proc/self/clear_refs", "5");
    let (rss, cpu, t) = (status_mb("VmRSS:"), cpu_ms(), Instant::now());
    model_cache::want(&Want::of_world(&ed.world));
    scene.models = Some(fio_app::models::Models::new(&root));
    let (mut drawn, mut read, mut vertices) = (None, None, 0);
    while drawn.is_none() || read.is_none() {
        scene.sync_entities(&ed.world, None, [0.0; 3]);
        let models = scene.models.as_mut().unwrap();
        // What the GPU's copy does.
        for id in 0..models.cache.models.len() as u32 {
            vertices += models.cache.take_vertices(id).map_or(0, |v| v.len());
        }
        if !models.cache.loading() && drawn.is_none() {
            drawn = Some(ms(t));
            model_cache::warm(root.clone(), Want::of_world(&ed.world));
            // (Its thread is not seen until it has its name.)
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if drawn.is_some() && !warming() {
            read.get_or_insert_with(|| ms(t));
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let n = scene.models.as_ref().unwrap().cache.models.len();
    println!(
        "{n} models drawn after {:.0} ms ({vertices} vertices), collision read after {:.0} ms, cpu {:.0} ms",
        drawn.unwrap(),
        read.unwrap(),
        cpu_ms() - cpu
    );
    println!(
        "memory before {rss:.0} MB, peak +{:.0} MB, after +{:.0} MB",
        status_mb("VmHWM:") - rss,
        status_mb("VmRSS:") - rss
    );
    press_f5(&mut ed, &root, "first F5");
}

/// F5 with no model read yet (a game's first map, a test, a tool).
#[test]
#[ignore]
fn play_with_nothing_read() {
    let (mut ed, root) = open_big();
    ed.refresh_grid_prep();
    let _ = std::fs::write("/proc/self/clear_refs", "5");
    let rss = status_mb("VmRSS:");
    let wants = Want::of_world(&ed.world);
    let (t, cpu) = (Instant::now(), cpu_ms());
    model_cache::prefetch(&mut Assets::new(&root), &wants);
    println!(
        "{} wants read in {:.0} ms, cpu {:.0} ms, peak +{:.0} MB, after +{:.0} MB",
        wants.len(),
        ms(t),
        cpu_ms() - cpu,
        status_mb("VmHWM:") - rss,
        status_mb("VmRSS:") - rss
    );
    press_f5(&mut ed, &root, "F5 after it");
}

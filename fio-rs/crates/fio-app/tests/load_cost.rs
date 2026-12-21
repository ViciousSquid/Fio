//! Where opening a map and pressing F5 spend their time (Rust only; not a
//! comparison with Python). Ignored by default: run with
//! `cargo test --release -p fio-app --test load_cost -- --ignored --nocapture`.

use fio_app::scene::Scene;
use fio_editor::Editor;
use fio_entities::EntityContext;
use std::time::Instant;

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

#[test]
#[ignore]
fn load_cost_per_map() {
    let root = format!("{}/../../..", env!("CARGO_MANIFEST_DIR"));
    let mut maps: Vec<_> = std::fs::read_dir(format!("{root}/maps"))
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .collect();
    maps.sort();
    println!(
        "{:<32} {:>7} {:>7} {:>9} {:>9} {:>9} {:>9}",
        "map", "brushes", "things", "open ms", "scene ms", "ents ms", "F5 ms"
    );
    for map in maps {
        let registry = fio_editor::default_registry(Some(std::path::Path::new(&root)));
        let t = Instant::now();
        let Ok(mut ed) = Editor::open(&map, registry, EntityContext::deterministic()) else {
            continue;
        };
        let open = ms(t);
        let mut scene = Scene::new();
        scene.textures = Some(fio_app::textures::Textures::new(std::path::Path::new(
            &root,
        )));
        let t = Instant::now();
        scene.sync(&mut ed.world, &ed.selection);
        let build = ms(t);
        let t = Instant::now();
        scene.sync_entities(&ed.world, None, [0.0; 3]);
        let ents = ms(t);
        let t = Instant::now();
        let s = fio_sim::PlaySession::start(&mut ed.world);
        let f5 = ms(t);
        if let Some(s) = s {
            s.stop(&mut ed.world);
        }
        println!(
            "{:<32} {:>7} {:>7} {:>9.1} {:>9.1} {:>9.1} {:>9.1}",
            map.file_stem().unwrap().to_string_lossy(),
            ed.world.brushes.len(),
            ed.world.things.len(),
            open,
            build,
            ents,
            f5
        );
    }
}

/// Opening the biggest shipped map alone (for a profiler:
/// `valgrind --tool=callgrind --toggle-collect='*open_big_map*'`).
#[test]
#[ignore]
fn open_big_map() {
    let root = format!("{}/../../..", env!("CARGO_MANIFEST_DIR"));
    let map = format!("{root}/maps/Office_1970s.json");
    let registry = fio_editor::default_registry(Some(std::path::Path::new(&root)));
    let t = Instant::now();
    let ed = Editor::open(&map, registry, EntityContext::deterministic()).unwrap();
    println!("open {:.1} ms, {} brushes", ms(t), ed.world.brushes.len());
}

fn rss_mb() -> f64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    s.lines()
        .find(|l| l.starts_with("VmRSS:"))
        .and_then(|l| l.split_whitespace().nth(1)?.parse::<f64>().ok())
        .map_or(0.0, |kb| kb / 1024.0)
}

/// What the big map's records cost to hold and to copy: resident memory
/// after opening it, then a copy of every record (undo snapshots, Play's
/// authored state and saves copy records) and the level built for a save.
#[test]
#[ignore]
fn big_map_records_memory() {
    let root = format!("{}/../../..", env!("CARGO_MANIFEST_DIR"));
    let map = format!("{root}/maps/Office_1970s.json");
    let before = rss_mb();
    let registry = fio_editor::default_registry(Some(std::path::Path::new(&root)));
    let ed = Editor::open(&map, registry, EntityContext::deterministic()).unwrap();
    let opened = rss_mb();
    let t = Instant::now();
    let copy = (
        ed.world.brushes.records.clone(),
        ed.world.things.props.clone(),
        ed.world.things.shape.clone(),
    );
    let clone_ms = ms(t);
    let copied = rss_mb();
    let t = Instant::now();
    let level = ed.world.to_level();
    let level_ms = ms(t);
    println!(
        "open +{:.1} MB; copy of every record {:.1} ms, +{:.1} MB; to_level {:.1} ms",
        opened - before,
        clone_ms,
        copied - opened,
        level_ms
    );
    drop((copy, level));
}

/// F5 on the biggest shipped map alone (for a profiler:
/// `valgrind --tool=callgrind --toggle-collect='*PlaySession*start*'`).
#[test]
#[ignore]
fn play_big_map() {
    let root = format!("{}/../../..", env!("CARGO_MANIFEST_DIR"));
    let map = format!(
        "{root}/maps/{}.json",
        std::env::var("FIO_MAP").unwrap_or("Office_1970s".into())
    );
    let registry = fio_editor::default_registry(Some(std::path::Path::new(&root)));
    let mut ed = Editor::open(&map, registry, EntityContext::deterministic()).unwrap();
    let project = std::path::PathBuf::from(&root);
    // As the app does: the editor keeps the grid's per-brush data (refreshed
    // on the owner thread after the map opens), F5 borrows it, Stop gives
    // it back; the second F5 finds it current again.
    ed.refresh_grid_prep();
    // The editor's view holds the terrains it draws; F5 takes the same.
    let _terrains = fio_sim::terrain::TerrainSet::shared(&ed.world);
    // `FIO_PREWARM`: the models read ahead first, as the editor does in the
    // background when a map opens (`model_cache::warm`).
    if std::env::var_os("FIO_PREWARM").is_some() {
        let t = Instant::now();
        let wants = fio_sim::model_cache::Want::of_world(&ed.world);
        fio_sim::model_cache::prefetch(&mut fio_sim::assets::Assets::new(&project), &wants);
        println!("read ahead {:.1} ms", ms(t));
    }
    // `FIO_PROF`: each press's stages (the main thread's), and the time
    // each worker spent in each stage it was handed.
    let prof = std::env::var_os("FIO_PROF").is_some();
    fio_prof::set_enabled(prof);
    // `FIO_PRESSES`: how many times F5 is pressed (3); from the second,
    // each stage's median is printed at the end.
    let presses: usize = std::env::var("FIO_PRESSES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3);
    let mut warm: Vec<(&'static str, Vec<f64>)> = Vec::new();
    for i in 0..presses {
        let press = format!("F5 #{}", i + 1);
        fio_prof::take();
        let t = Instant::now();
        let s = fio_sim::PlaySession::start_prepared(&mut ed.world, &project, &mut ed.grid_prep);
        let took = ms(t);
        println!("{press} {took:.1} ms");
        if i > 0 {
            match warm.iter_mut().find(|(n, _)| *n == "total") {
                Some(e) => e.1.push(took),
                None => warm.push(("total", vec![took])),
            }
        }
        if prof {
            for th in fio_prof::take() {
                let main = th.spans.iter().any(|sp| sp.name == "play start");
                let mut by: Vec<(&str, u64)> = Vec::new();
                for sp in &th.spans {
                    let depth: u8 = std::env::var("FIO_PROF_DEPTH")
                        .ok()
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(1);
                    let keep = if main {
                        sp.depth == depth
                    } else {
                        sp.depth == 0
                    };
                    if !keep {
                        continue;
                    }
                    let d = sp.end_ns - sp.start_ns;
                    match by.iter_mut().find(|(n, _)| *n == sp.name) {
                        Some(e) => e.1 += d,
                        None => by.push((sp.name, d)),
                    }
                }
                if by.is_empty() {
                    continue;
                }
                let row: Vec<String> = by
                    .iter()
                    .map(|(n, d)| format!("{n} {:.1}", *d as f64 / 1e6))
                    .collect();
                println!("  {}: {}", th.thread, row.join(", "));
                if main && i > 0 {
                    for (n, d) in &by {
                        let d = *d as f64 / 1e6;
                        match warm.iter_mut().find(|(m, _)| m == n) {
                            Some(e) => e.1.push(d),
                            None => warm.push((n, vec![d])),
                        }
                    }
                }
            }
        }
        let t = Instant::now();
        let prep = s.and_then(|s| s.stop(&mut ed.world));
        if i > 0 {
            match warm.iter_mut().find(|(n, _)| *n == "Stop") {
                Some(e) => e.1.push(ms(t)),
                None => warm.push(("Stop", vec![ms(t)])),
            }
        }
        if let Some(prep) = prep {
            ed.grid_prep = prep;
        }
        ed.refresh_grid_prep();
    }
    if presses > 1 {
        let row: Vec<String> = warm
            .iter_mut()
            .map(|(n, v)| {
                v.sort_by(f64::total_cmp);
                format!("{n} {:.1}", v[v.len() / 2])
            })
            .collect();
        println!("medians from the second press: {}", row.join(", "));
    }
}

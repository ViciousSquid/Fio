//! What a tick of a Multiplayer match costs, arena by arena, with its bots
//! fighting: a measurement, not a test of what is right. Ignored by default:
//!
//! ```text
//! cargo test --release -p fio-app --bin fio-app what_a_match_costs -- --ignored --nocapture
//! ```
//!
//! * `FIO_COST_MAPS`: the arenas, by their maps' names with a comma between
//!   (every arena of the package, and the three of `maps/` that are not in it
//!   yet, otherwise). One of `maps/` that the package has not is played with
//!   no navigation.
//! * `FIO_COST_SECONDS`: how long each is played (120).
//! * `FIO_COST_BOTS`: how many bots (8).
//! * `FIO_COST_MODE`: the mode for all of them (`flags` for a `CTF_` map,
//!   `free` otherwise, and `flying_flags` for CTF_Fortress).
//!
//! A tick has 16.7 ms at 60 Hz. Printed for each arena: the tick's median,
//! 99th percentile and worst; how many ticks took longer than a millisecond;
//! what the console's commands of a tick took besides (a game's code asks
//! for much by them); and what the bots made of it, so that it is seen that
//! they fought.

use std::path::Path;
use std::time::Instant;

use crate::example_game_tests::{example, folder, package_with, play};
use crate::files_tests::one_package;
use crate::multiplayer_tests::rows;

const ARENAS: &str =
    "crossfire,DM_Retro,DM_Fan,CTF_Tunnel,CTF_Causeway,CTF_Fortress,DM_Station,DM_Overgrown,CTF_Blockout";

fn mode_of(map: &str) -> &'static str {
    match map {
        "CTF_Fortress" => "flying_flags",
        m if m.starts_with("CTF_") || m == "crossfire" => "flags",
        _ => "free",
    }
}

/// A map of `maps/` that the example has not, put in it.
fn lend(project: &Path, map: &str) {
    if example("multiplayer")
        .join(format!("maps/{map}.json"))
        .is_file()
    {
        return;
    }
    let root = fio_sim::assets::default_project_root();
    std::fs::copy(
        root.join(format!("maps/{map}.json")),
        project.join(format!("maps/{map}.json")),
    )
    .unwrap();
    let arenas = project.join("game/data/arenas.txt");
    let known = std::fs::read_to_string(&arenas).unwrap();
    let line = format!("{map} {} 8 {map}: Lent\n", mode_of(map));
    std::fs::write(arenas, known + &line).unwrap();
}

fn at(sorted: &[f64], share: f64) -> f64 {
    sorted[((sorted.len() - 1) as f64 * share) as usize]
}

/// The resident memory, in MB (Linux; 0 elsewhere).
fn resident() -> f64 {
    let Ok(text) = std::fs::read_to_string("/proc/self/statm") else {
        return 0.0;
    };
    let pages: f64 = text
        .split(' ')
        .nth(1)
        .and_then(|p| p.parse().ok())
        .unwrap_or(0.0);
    pages * 4096.0 / (1024.0 * 1024.0)
}

#[test]
#[ignore = "a measurement"]
fn what_a_match_costs() {
    let _one = one_package();
    let var = |name: &str, or: &str| std::env::var(name).unwrap_or(or.into());
    let seconds: usize = var("FIO_COST_SECONDS", "120").parse().unwrap();
    let bots = var("FIO_COST_BOTS", "8");
    let maps = var("FIO_COST_MAPS", ARENAS);
    println!(
        "{:<14} {:<12} {:>9} {:>9} {:>9} {:>6} {:>10} {:>10} {:>9} {:>7} {:>7}",
        "arena",
        "mode",
        "median ms",
        "p99 ms",
        "worst ms",
        ">1 ms",
        "cmds p50",
        "cmds worst",
        "start ms",
        "deaths",
        "MB +"
    );
    for map in maps.split(',').map(str::trim).filter(|m| !m.is_empty()) {
        let mode = var("FIO_COST_MODE", mode_of(map));
        let dir = folder(&format!("multiplayer-cost-{map}"));
        let rules = [
            ("menu", "no"),
            ("countdown", "0"),
            ("time_limit", "0"),
            ("capture_limit", "0"),
            ("bots", bots.as_str()),
            ("mode", mode.as_str()),
        ];
        let file = package_with(&dir, "multiplayer", map, &rules, |p| lend(p, map));
        let began = Instant::now();
        let mut a = play(&dir, &file);
        let start_ms = began.elapsed().as_secs_f64() * 1000.0;
        let memory = resident();
        let (mut ticks, mut commands) = (Vec::new(), Vec::new());
        for _ in 0..seconds * 60 {
            let t0 = Instant::now();
            a.run_map_commands();
            let t1 = Instant::now();
            a.session.as_mut().unwrap().tick_on(&mut a.ed.world);
            let t2 = Instant::now();
            commands.push((t1 - t0).as_secs_f64() * 1000.0);
            ticks.push((t2 - t1).as_secs_f64() * 1000.0);
        }
        let running = (a.session.as_ref().unwrap().game.as_ref()).is_some_and(|g| g.running());
        let deaths: i32 = rows(&mut a).iter().map(|r| r.deaths).sum();
        let grew = resident() - memory;
        let slow = ticks.iter().filter(|t| **t > 1.0).count();
        ticks.sort_by(f64::total_cmp);
        commands.sort_by(f64::total_cmp);
        println!(
            "{:<14} {:<12} {:>9.4} {:>9.3} {:>9.3} {:>6} {:>10.4} {:>10.3} {:>9.0} {:>7} {:>7.1}{}",
            map,
            mode,
            at(&ticks, 0.5),
            at(&ticks, 0.99),
            at(&ticks, 1.0),
            slow,
            at(&commands, 0.5),
            at(&commands, 1.0),
            start_ms,
            deaths,
            grew,
            if running {
                ""
            } else {
                "  (the game's code stopped)"
            }
        );
        drop(a);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

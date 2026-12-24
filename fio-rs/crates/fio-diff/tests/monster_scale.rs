//! Hundreds of monsters, whole ticks: what a map with 800 of them costs.
//!
//! * `battle`: teams in an arena, every one in sight of every other;
//! * `horde`: no teams, all after a player who stands among them;
//! * `maze`: the horde among pillars, with loose props: walls to slide
//!   along, sight to lose, bodies to push;
//! * `asleep`: nobody has seen the player yet;
//! * `spread`: over a Big World map, the player crossing it cell by cell, so
//!   the four tiers are all there and most monsters are parked;
//! * `office`: the same in the office map, among its thousands of brushes.
//!
//! `a_horde_is_the_same_on_any_number_of_threads` always runs.
//! `whole_tick_cost` (ignored; `--ignored --nocapture`) prints the tick
//! (logic, the drawn tables, the AI) and what its stages take. It reads
//! `MONSTERS` (800), `TICKS` (600), `SCENES` (all), `WORKERS` (1 and all),
//! `DISK` (off: far cells are kept on the disk) and
//! `STAGES` (off: they are timed apart, as the timing costs a little) and
//! `RUNS` (1: more give each tick's quickest). `play_start_cost` (ignored
//! too) prints what F5 costs on them, by stage.

use fio_diff::{load_world_doc, workspace_root};
use fio_json::Value;
use fio_sim::input::{Keys, TickInput};
use fio_sim::publish::Frame;
use fio_sim::PlaySession;
use std::collections::BTreeMap;
use std::time::Instant;

const SCENES: [&str; 6] = ["battle", "horde", "maze", "asleep", "spread", "office"];

fn read(path: &str) -> Value {
    fio_json::parse_bytes(&std::fs::read(workspace_root().join(path)).unwrap()).unwrap()
}

fn root() -> std::path::PathBuf {
    workspace_root().join("..").canonicalize().unwrap()
}

fn list<'a>(doc: &'a mut Value, key: &str) -> &'a mut Vec<Value> {
    let doc = doc.as_object_mut().unwrap();
    doc.get_mut(key).unwrap().as_array_mut().unwrap()
}

fn is(t: &Value, kind: &str) -> bool {
    t.get("type").and_then(Value::as_str) == Some(kind)
}

fn set(t: &mut Value, key: &str, to: Value) {
    let p = t.as_object_mut().unwrap().get_mut("properties").unwrap();
    p.as_object_mut().unwrap().insert(key, to);
}

fn put(t: &mut Value, pos: [f64; 3]) {
    t.as_object_mut().unwrap().insert("pos", Value::vec3(pos));
}

/// The `i`th of `n` places on a square of side `side`, by rows.
fn place(i: usize, n: usize, side: f64) -> (f64, f64) {
    let cols = (n as f64).sqrt().ceil() as usize;
    let step = side / cols as f64;
    let at = |k: usize| (k as f64 + 0.5) * step - side / 2.0;
    (at(i % cols), at(i / cols))
}

fn scene(name: &str, n: usize) -> Value {
    if name == "office" {
        let maps = fio_format::pack_maps::files(&root().join("maps"));
        let map = maps.iter().find(|m| m.ends_with("Office_1970s.json"));
        let text = fio_format::pack_maps::read(map.expect("the office map")).unwrap();
        let mut doc = fio_json::parse_bytes(&text).unwrap();
        let like = scene("spread", 1);
        let monster = like.get("things").and_then(Value::as_array).unwrap();
        let monster = monster.iter().find(|t| is(t, "monster")).unwrap().clone();
        let things = list(&mut doc, "things");
        let at: Vec<[f64; 3]> = things
            .iter()
            .filter_map(|t| t.get("pos").and_then(Value::as_vec3))
            .collect();
        for i in 0..n {
            // (Beside what the map has, all over it.)
            let [x, y, z] = at[i * at.len() / n];
            things.push(one(&monster, i, [x + 40.0, y + 40.0, z + 40.0], true));
        }
        return doc;
    }
    if name == "spread" {
        let mut doc = read("diff/fixtures/maps/BigWorld_streaming_test.json");
        let things = list(&mut doc, "things");
        let monster = things.iter().find(|t| is(t, "monster")).unwrap().clone();
        things.retain(|t| !is(t, "monster"));
        for i in 0..n {
            let (x, z) = place(i, n, 14_000.0);
            things.push(one(&monster, i, [x, 260.0, z], true));
        }
        return doc;
    }
    let mut doc = read("diff/maps/Monster_Arena_8x128.json");
    let things = list(&mut doc, "things");
    let monster = things.iter().find(|t| is(t, "monster")).unwrap().clone();
    if name == "battle" {
        // As many of each team.
        let mut i = 0;
        things.retain(|t| {
            i += usize::from(is(t, "monster"));
            !is(t, "monster") || (i * n) / 1024 != ((i - 1) * n) / 1024
        });
        return doc;
    }
    things.retain(|t| !is(t, "monster"));
    for i in 0..n {
        let (x, z) = place(i, n, 3400.0);
        things.push(one(&monster, i, [x, 96.0, z], name != "asleep"));
    }
    if name != "asleep" {
        for t in things.iter_mut().filter(|t| is(t, "playerstart")) {
            put(t, [0.0, 64.0, 0.0]);
        }
    }
    if name == "maze" {
        let mut prop = list(
            &mut read("diff/fixtures/maps/BigWorld_streaming_test.json"),
            "things",
        )
        .iter()
        .find(|t| is(t, "prop_physics"))
        .unwrap()
        .clone();
        set(&mut prop, "collect_enabled", Value::Bool(false));
        set(&mut prop, "mass", Value::Float(20.0));
        for i in 0..100 {
            let (x, z) = place(i, 100, 3000.0);
            let mut p = prop.clone();
            put(&mut p, [x + 60.0, 40.0, z + 60.0]);
            set(&mut p, "id", id(0xd, i));
            things.push(p);
        }
        let brushes = list(&mut doc, "brushes");
        let wall = brushes[2].clone();
        for i in 0..400 {
            let (x, z) = place(i, 400, 3500.0);
            let mut b = wall.clone();
            let o = b.as_object_mut().unwrap();
            o.insert("pos", Value::vec3([x, 128.0, z]));
            let long = if i % 2 == 0 {
                [96.0, 256.0, 16.0]
            } else {
                [16.0, 256.0, 96.0]
            };
            o.insert("size", Value::vec3(long));
            o.insert("id", id(0xb, i));
            brushes.push(b);
        }
    }
    doc
}

fn id(kind: u32, i: usize) -> Value {
    Value::Str(format!("{kind:08x}-1000-4000-8000-{i:012x}"))
}

fn one(like: &Value, i: usize, at: [f64; 3], awake: bool) -> Value {
    let mut m = like.clone();
    put(&mut m, at);
    set(&mut m, "id", id(0xe, i));
    set(&mut m, "name", Value::Str(format!("Crowd_{i}")));
    set(&mut m, "monster_id", Value::Int(i as i64));
    set(&mut m, "team", Value::Str(String::new()));
    set(&mut m, "awake", Value::Bool(awake));
    set(&mut m, "wake_on_sight", Value::Bool(true));
    m
}

/// The player walks a slow circle.
fn input(tick: u64) -> TickInput {
    let mut input = TickInput::default();
    if tick % 40 < 10 {
        input.keys = Keys::W;
    }
    input.mouse = (3.0, 0.0);
    input
}

/// Across the map and back, 500 units a second each way: a cell's edge every
/// second or so. (Set down where it should be: walls do not hold it up.)
fn crossing(tick: u64, (low, high): ([f64; 3], [f64; 3])) -> [f32; 2] {
    let there = |axis: usize, from: f64| {
        let span = (high[axis] - low[axis]).max(1.0);
        let gone = (tick as f64 * 500.0 / 60.0 + from * span) % (2.0 * span);
        (low[axis] + gone.min(2.0 * span - gone)) as f32
    };
    [there(0, 0.1), there(2, 0.6)]
}

struct Run {
    /// Milliseconds: the logic tick, the drawn tables, the AI.
    cost: Vec<[f64; 3]>,
    stages: BTreeMap<&'static str, f64>,
    /// The dearest tick after the first ones: its number, its cost, its stages.
    worst: (u64, f64, BTreeMap<&'static str, f64>),
    /// Every thing's record and place, as one number.
    end: u64,
    alive: usize,
    /// Scenery models and bodies not made by the end (`PlaySession::unmade`).
    unmade: (usize, usize),
}

fn run(name: &str, n: usize, ticks: u64, stages: bool) -> Run {
    let mut w = load_world_doc(&scene(name, n)).unwrap();
    let mut s = PlaySession::start_in(&mut w, &root()).unwrap();
    if std::env::var_os("DISK").is_some() {
        let store = fio_sim::streaming::page_store::StoreOptions {
            dir: std::env::temp_dir().join("fio-monster-scale"),
            ..Default::default()
        };
        let options = fio_sim::streaming::paging::PagingOptions { store, map: None };
        s.stream_from_disk(&mut w, &options);
    }
    let mut ends = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in &w.things.pos {
        for (axis, v) in p.to_array().into_iter().enumerate() {
            ends.0[axis] = ends.0[axis].min(v);
            ends.1[axis] = ends.1[axis].max(v);
        }
    }
    let crosses = matches!(name, "spread" | "office");
    s.players[0].vitals.god_mode = true;
    let mut frame = Frame::default();
    let mut out = Run {
        cost: Vec::new(),
        stages: BTreeMap::new(),
        worst: (0, 0.0, BTreeMap::new()),
        end: 0,
        alive: 0,
        unmade: (0, 0),
    };
    fio_prof::set_enabled(stages);
    let _ = fio_prof::take();
    for i in 0..ticks {
        let mut input = input(i);
        if crosses {
            input = TickInput::default();
            let [x, z] = crossing(i, ends);
            let body = &mut s.players.body;
            (body.pos.x, body.pos.z) = (x, z);
        }
        let t = Instant::now();
        s.step(&mut w, &input);
        let logic = t.elapsed();
        PlaySession::publish(&w, Some(&s), &mut frame);
        let drawn = t.elapsed();
        s.step_monster_ai(&mut w);
        let all = t.elapsed();
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
        out.cost
            .push([ms(logic), ms(drawn - logic), ms(all - drawn)]);
        s.take_sounds();
        if stages {
            let mut now = BTreeMap::new();
            for t in fio_prof::take() {
                // (This thread's: the others work inside its stages.)
                if t.spans.iter().any(|s| s.name == "tick") {
                    for s in t.spans {
                        *now.entry(s.name).or_default() += (s.end_ns - s.start_ns) as f64 * 1e-6;
                    }
                }
            }
            for (stage, ms) in &now {
                *out.stages.entry(stage).or_default() += ms;
            }
            if i >= 30 && ms(all) > out.worst.1 {
                out.worst = (i, ms(all), now);
            }
        }
    }
    fio_prof::set_enabled(false);
    s.whole_world(&mut w);
    // (And what nobody came near, as if Play had made it all.)
    out.unmade = s.unmade();
    s.make_everything(&mut w);
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    use std::hash::{Hash, Hasher};
    for r in 0..w.things.len() {
        // (The streaming's keys and switches apart: by what they say.)
        let mut own = w.things.props[r].clone();
        own.retain(|k, _| {
            let streams = k.starts_with("_bw_") || matches!(k, "bw_active" | "_sim_tier");
            !streams && !matches!(k, "hidden" | "disabled")
        });
        format!("{own:?}").hash(&mut hash);
        let t = &w.things;
        (t.hidden(r), t.disabled(r), t.tier_of(r)).hash(&mut hash);
        w.things.pos[r].to_array().map(f64::to_bits).hash(&mut hash);
        let dead = w.things.props[r].get("dead").is_some_and(Value::truthy);
        out.alive += usize::from(&*w.things.kind[r] == "monster" && !dead);
    }
    out.end = hash.finish();
    out
}

#[test]
fn a_horde_is_the_same_on_any_number_of_threads() {
    for name in ["maze", "spread"] {
        let one = fio_par::with_threads(1, || run(name, 300, 90, false));
        let four = fio_par::with_threads(4, || run(name, 300, 90, false));
        assert_eq!(one.end, four.end, "{name}");
        assert!(one.alive > 0, "{name}");
    }
}

#[test]
#[ignore]
fn whole_tick_cost() {
    let number = |key: &str, or: usize| std::env::var(key).map_or(or, |v| v.parse().unwrap());
    let (n, ticks) = (number("MONSTERS", 800), number("TICKS", 600) as u64);
    let scenes = std::env::var("SCENES").unwrap_or(SCENES.join(","));
    let workers = std::env::var("WORKERS").unwrap_or(format!("1,{}", fio_par::threads()));
    let stages = std::env::var_os("STAGES").is_some();
    for name in scenes.split(',') {
        for k in workers.split(',').map(|k| k.parse::<usize>().unwrap()) {
            // (`RUNS` of them: each tick by the quickest it was, which is
            // what it costs on a machine that is doing something else too.)
            let one = || fio_par::with_threads(k, || run(name, n, ticks, stages));
            let mut r = one();
            for _ in 1..number("RUNS", 1) {
                let again = one();
                assert_eq!(again.end, r.end, "{name}");
                for (a, b) in r.cost.iter_mut().zip(&again.cost) {
                    if b.iter().sum::<f64>() < a.iter().sum() {
                        *a = *b;
                    }
                }
            }
            // (The first ticks load what the rest have.)
            let after = &r.cost[30.min(r.cost.len() / 2)..];
            let mean = |c: usize| after.iter().map(|t| t[c]).sum::<f64>() / after.len() as f64;
            let mut whole: Vec<f64> = after.iter().map(|t| t.iter().sum()).collect();
            whole.sort_by(f64::total_cmp);
            let at = |q: f64| whole[((whole.len() - 1) as f64 * q) as usize];
            println!(
                "{name:<7} {n} x{k:<2} mean {:.3} = logic {:.3} + drawn {:.3} + ai {:.3}; median {:.3} p99 {:.3} worst {:.3} ms; {} alive; {:?} unmade; {:016x}",
                mean(0) + mean(1) + mean(2), mean(0), mean(1), mean(2), at(0.5), at(0.99), at(1.0), r.alive, r.unmade, r.end
            );
            let mut by: Vec<_> = r.stages.into_iter().collect();
            by.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (stage, ms) in by.iter().take(22) {
                println!("    {:>8.4} ms a tick  {stage}", ms / ticks as f64);
            }
            let mut dear: Vec<_> = r.worst.2.into_iter().collect();
            dear.sort_by(|a, b| b.1.total_cmp(&a.1));
            if !dear.is_empty() {
                let most = dear.iter().take(9).map(|(s, ms)| format!("{s} {ms:.2}"));
                let most: Vec<String> = most.collect();
                println!(
                    "    tick {}: {:.2} ms: {}",
                    r.worst.0,
                    r.worst.1,
                    most.join(", ")
                );
            }
        }
    }
}

/// What F5 costs, by stage: the first press, then the middle of `PRESSES`
/// (15) more with every file read. `SCENES` may name maps of `maps/` too
/// (`Simple_Map_Test.json`).
#[test]
#[ignore]
fn play_start_cost() {
    let number = |key: &str, or: usize| std::env::var(key).map_or(or, |v| v.parse().unwrap());
    let (n, presses) = (number("MONSTERS", 800), number("PRESSES", 15));
    let scenes = std::env::var("SCENES").unwrap_or("office,spread".into());
    let middle = |mut v: Vec<f64>| {
        v.sort_by(f64::total_cmp);
        (v[v.len() / 2], v[0], v[v.len() - 1])
    };
    for name in scenes.split(',') {
        let doc = match name.strip_suffix(".json") {
            Some(_) => read(&format!("../maps/{name}")),
            None => scene(name, n),
        };
        let mut w = load_world_doc(&doc).unwrap();
        let mut prep = fio_physics::grid_prep::BrushPrep::new();
        let t = Instant::now();
        prep.refresh(&mut w);
        println!(
            "{name} brushes prepared {:.2} ms",
            t.elapsed().as_secs_f64() * 1e3
        );
        let mut stages: BTreeMap<(usize, &'static str), Vec<f64>> = BTreeMap::new();
        let (mut starts, mut stops) = (Vec::new(), Vec::new());
        for press in 0..=presses {
            fio_prof::set_enabled(true);
            let _ = fio_prof::take();
            let t = Instant::now();
            let s = PlaySession::start_prepared(&mut w, &root(), &mut prep).unwrap();
            let took = t.elapsed().as_secs_f64() * 1e3;
            let threads = fio_prof::take();
            fio_prof::set_enabled(false);
            let t = Instant::now();
            prep = s.stop(&mut w).unwrap();
            prep.refresh(&mut w);
            let stop = t.elapsed().as_secs_f64() * 1e3;
            if press == 0 {
                println!("{name} first F5 {took:.1} ms");
            } else {
                starts.push(took);
                stops.push(stop);
            }
            let main = |t: &fio_prof::ThreadSpans| t.spans.iter().any(|s| s.name == "play start");
            for t in threads.into_iter().filter(main) {
                let mut spans = t.spans;
                spans.sort_by_key(|s| s.start_ns);
                let mut now: BTreeMap<(usize, &'static str), f64> = BTreeMap::new();
                for s in spans.iter().filter(|s| s.depth > 0) {
                    let place = stages.keys().chain(now.keys());
                    let known = place.clone().find(|k| k.1 == s.name).copied();
                    let next = place.map(|k| k.0 + 1).max().unwrap_or(0);
                    let ms = (s.end_ns - s.start_ns) as f64 * 1e-6;
                    *now.entry(known.unwrap_or((next, s.name))).or_default() += ms;
                }
                if press == 0 {
                    let mut dear: Vec<_> = now.into_iter().collect();
                    dear.sort_by(|a, b| b.1.total_cmp(&a.1));
                    let dear = dear.iter().take(6);
                    let dear: Vec<String> =
                        dear.map(|(k, ms)| format!("{} {ms:.1}", k.1)).collect();
                    println!("    {}", dear.join(", "));
                    continue;
                }
                for (k, ms) in now {
                    stages.entry(k).or_default().push(ms);
                }
            }
        }
        let (mid, low, high) = middle(starts);
        println!("{name} {n}: later F5 {mid:.2} ms ({low:.2}-{high:.2})");
        for ((_, stage), ms) in stages {
            let (mid, low, high) = middle(ms);
            println!("    {mid:>8.2} ms ({low:.2}-{high:.2})  {stage}");
        }
        let (mid, low, high) = middle(stops);
        println!("    {mid:>8.2} ms ({low:.2}-{high:.2})  Stop and prep refresh");
    }
}

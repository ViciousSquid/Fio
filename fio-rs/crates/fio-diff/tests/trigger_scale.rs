//! Many triggers: what polling them costs, in time and in allocations, and
//! that they do the same on any number of workers.
//!
//! * `office`: the office map with its own 123 triggers, the player crossing
//!   it cell by cell;
//! * `many`: `TRIGGERS` (400) triggers and `MONSTERS` (800) monsters over the
//!   Big World test map: half of the triggers wait for the use key, the
//!   others for the player, a prop or a monster to come in.
//!
//! `triggers_are_the_same_on_any_number_of_threads` always runs.
//! `trigger_cost` (ignored; `--ignored --nocapture`) prints a tick's time,
//! what of it is the triggers' and how often it allocates. It reads
//! `TICKS` (1200) and `SCENES` (both). The digest it ends with is of every
//! output fired, of who is in which trigger once a second, and of the prompts.

use fio_diff::{load_world_doc, workspace_root};
use fio_json::Value;
use fio_sim::input::TickInput;
use fio_sim::PlaySession;
use std::alloc::{GlobalAlloc, Layout, System};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

struct Counted;
static MADE: AtomicU64 = AtomicU64::new(0);

unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        MADE.fetch_add(1, Ordering::Relaxed);
        System.alloc(l)
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        System.dealloc(p, l)
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        MADE.fetch_add(1, Ordering::Relaxed);
        System.realloc(p, l, n)
    }
}

#[global_allocator]
static ALLOCATOR: Counted = Counted;

fn root() -> std::path::PathBuf {
    workspace_root().join("..").canonicalize().unwrap()
}

fn text(s: &str) -> Value {
    Value::Str(s.to_string())
}

fn scene(name: &str, triggers: usize, monsters: usize) -> Value {
    if name == "office" {
        let maps = fio_format::pack_maps::files(&root().join("maps"));
        let map = maps.iter().find(|m| m.ends_with("Office_1970s.json"));
        let bytes = fio_format::pack_maps::read(map.expect("the office map")).unwrap();
        return fio_json::parse_bytes(&bytes).unwrap();
    }
    let map = workspace_root().join("diff/fixtures/maps/BigWorld_streaming_test.json");
    let mut doc = fio_json::parse_bytes(&std::fs::read(map).unwrap()).unwrap();
    let at = |i: usize, n: usize| {
        let cols = (n as f64).sqrt().ceil() as usize;
        let step = 14_000.0 / cols as f64;
        let place = |k: usize| (k as f64 + 0.5) * step - 7_000.0;
        (place(i % cols), place(i / cols))
    };
    let of = |doc: &mut Value, key: &str, f: &mut dyn FnMut(&mut Vec<Value>)| {
        let doc = doc.as_object_mut().unwrap();
        f(doc.get_mut(key).unwrap().as_array_mut().unwrap());
    };
    of(&mut doc, "things", &mut |things| {
        let is = |t: &Value| t.get("type").and_then(Value::as_str) == Some("monster");
        let like = things.iter().find(|t| is(t)).unwrap().clone();
        for i in 0..monsters {
            let mut m = like.clone();
            let (x, z) = at(i, monsters);
            let o = m.as_object_mut().unwrap();
            o.insert("pos", Value::vec3([x, 260.0, z]));
            let p = o.get_mut("properties").unwrap().as_object_mut().unwrap();
            p.insert(
                "id",
                Value::Str(format!("0000000e-1000-4000-8000-{i:012x}")),
            );
            p.insert("name", Value::Str(format!("Crowd_{i}")));
            p.insert("awake", Value::Bool(true));
            things.push(m);
        }
    });
    of(&mut doc, "brushes", &mut |brushes| {
        for i in 0..triggers {
            let mut b = fio_json::Map::new();
            let (x, z) = at(i, triggers);
            b.insert(
                "id",
                Value::Str(format!("0000000a-1000-4000-8000-{i:012x}")),
            );
            b.insert("name", Value::Str(format!("Trigger_{i}")));
            b.insert("pos", Value::vec3([x, 260.0, z]));
            b.insert("size", Value::vec3([200.0, 400.0, 200.0]));
            b.insert("is_trigger", Value::Bool(true));
            b.insert("trigger_type", text("Multiple"));
            let (how, who) = match i % 8 {
                0 | 2 | 4 | 6 => ("use", "player"),
                1 | 3 => ("touch", "player"),
                5 => ("touch", "props"),
                _ => ("touch", "monsters"),
            };
            b.insert("trigger_activation", text(how));
            b.insert("trigger_filters", Value::Array(vec![text(who)]));
            b.insert(
                "trigger_poll_interval",
                Value::Float([1.0, 0.5, 0.25][i % 3]),
            );
            brushes.push(Value::Object(b));
        }
    });
    doc
}

struct Run {
    /// Milliseconds: the ticks, sorted, and of each what the triggers took.
    ticks: Vec<f64>,
    triggers: Vec<f64>,
    made: u64,
    fired: usize,
    end: u64,
}

fn run(name: &str, triggers: usize, monsters: usize, ticks: u64, timed: bool) -> Run {
    let mut w = load_world_doc(&scene(name, triggers, monsters)).unwrap();
    let mut s = PlaySession::start_in(&mut w, &root()).unwrap();
    s.players[0].vitals.god_mode = true;
    s.gameplay.state.outputs = Some(Vec::new());
    let on = |r: &usize| {
        w.brushes.records[*r]
            .get("is_trigger")
            .is_some_and(Value::truthy)
    };
    let stops: Vec<[f64; 3]> = (0..w.brushes.len())
        .filter(on)
        .map(|r| w.brushes.pos[r].to_array())
        .collect();
    let mut hash = std::collections::hash_map::DefaultHasher::new();
    let (mut all, mut of_triggers) = (Vec::new(), Vec::new());
    let (mut made, mut fired) = (0, 0);
    fio_prof::set_enabled(timed);
    let _ = fio_prof::take();
    for i in 0..ticks {
        // From trigger to trigger: a second and a half at each, using it.
        let stop = stops[(i / 90) as usize * 7 % stops.len()];
        let body = &mut s.players.body;
        body.pos.x = stop[0] as f32 + 20.0;
        body.pos.y = stop[1] as f32;
        body.pos.z = stop[2] as f32 + 20.0 + (i % 90) as f32;
        body.angle = std::f64::consts::PI;
        let input = TickInput {
            use_key: i % 30 == 10,
            ..Default::default()
        };
        let before = MADE.load(Ordering::Relaxed);
        let t = Instant::now();
        s.step(&mut w, &input);
        let took = t.elapsed();
        if i >= 30 {
            made += MADE.load(Ordering::Relaxed) - before;
            all.push(took.as_secs_f64() * 1e3);
        }
        s.step_monster_ai(&mut w);
        s.take_sounds();
        s.players.hud.hud_message.hash(&mut hash);
        if let Some(out) = s.gameplay.state.outputs.as_mut() {
            fired += out.len();
            for o in out.drain(..) {
                o.hash(&mut hash);
            }
        }
        if i % 60 == 59 {
            let saved = s.gameplay.io.triggers.to_saved(|e| e.0.to_string());
            fio_json::dumps_compact(&Value::Object(saved)).hash(&mut hash);
        }
        if timed {
            let mut ms = 0.0;
            for t in fio_prof::take() {
                for s in t.spans.iter().filter(|s| s.name == "triggers") {
                    ms += (s.end_ns - s.start_ns) as f64 * 1e-6;
                }
            }
            if i >= 30 {
                of_triggers.push(ms);
            }
        }
    }
    fio_prof::set_enabled(false);
    all.sort_by(f64::total_cmp);
    of_triggers.sort_by(f64::total_cmp);
    Run {
        ticks: all,
        triggers: of_triggers,
        made: made / (ticks - 30),
        fired,
        end: hash.finish(),
    }
}

#[test]
fn triggers_are_the_same_on_any_number_of_threads() {
    let one = fio_par::with_threads(1, || run("many", 60, 40, 400, false));
    let four = fio_par::with_threads(4, || run("many", 60, 40, 400, false));
    assert_eq!(one.end, four.end);
    assert!(one.fired > 0);
}

#[test]
#[ignore]
fn trigger_cost() {
    let number = |key: &str, or: usize| std::env::var(key).map_or(or, |v| v.parse().unwrap());
    let (n, m) = (number("TRIGGERS", 400), number("MONSTERS", 800));
    let scenes = std::env::var("SCENES").unwrap_or("office,many".into());
    for name in scenes.split(',') {
        let r = fio_par::with_threads(1, || run(name, n, m, number("TICKS", 1200) as u64, true));
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let at = |v: &[f64], q: f64| v[((v.len() - 1) as f64 * q) as usize] * 1e3;
        println!(
            "{name:<7} tick mean {:.1} us; triggers mean {:.2} median {:.2} p99 {:.1} worst {:.1} us; {} allocations a tick; {} fired; {:016x}",
            mean(&r.ticks) * 1e3,
            mean(&r.triggers) * 1e3,
            at(&r.triggers, 0.5),
            at(&r.triggers, 0.99),
            at(&r.triggers, 1.0),
            r.made,
            r.fired,
            r.end
        );
    }
}

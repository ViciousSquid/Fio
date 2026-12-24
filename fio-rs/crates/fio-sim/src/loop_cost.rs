//! What the play code that asks "which of all of them?" costs on a map with
//! thousands of brushes and hundreds of monsters.
//!
//! `cargo test --release -p fio-sim --lib loop_cost -- --ignored --nocapture`
//! prints microseconds a call, the middle of many. `LOOP_MAPS` picks among
//! `plain` (6,000 brushes and 800 monsters, no Big World) and `office` (the
//! office map with 800 monsters added).

use std::time::Instant;

use fio_json::Value;
use fio_math::{det, Vec3};
use fio_world::{Handle, World};

use crate::brush_bodies::PlayRuntime;
use crate::combat::Walls;
use crate::input::TickInput;
use crate::session::PlaySession;

/// A small generator of its own: the same worlds and rays every time.
pub(crate) struct Dice(pub u64);

impl Dice {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn within(&mut self, lo: f64, hi: f64) -> f64 {
        lo + self.unit() * (hi - lo)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn root() -> std::path::PathBuf {
    crate::assets::default_project_root()
}

pub(crate) fn load(doc: &Value) -> World {
    let mut reg = fio_entities::Registry::core(fio_entities::EntityEnv::default());
    fio_entities::plugins::register_shipped_plugins(&mut reg).unwrap();
    let mut cx = fio_entities::EntityContext::deterministic();
    let mut ids = fio_format::ids::OsUuids;
    let now = || "1970-01-01T00:00:00".into();
    fio_world::load::load_map(doc, &reg, &mut cx, &mut ids, now)
        .unwrap()
        .0
}

fn monster(i: usize, at: [f64; 3]) -> String {
    format!(
        r#"{{"type":"Monster","pos":[{},{},{}],"properties":{{"id":"{:08x}-0001-4000-8000-000000000000","name":"M{i}","health":100}}}}"#,
        at[0], at[1], at[2], i
    )
}

/// `brushes` brushes over a floor 14,000 units square, `monsters` monsters
/// on it, some props and Effects; no Big World.
pub(crate) fn plain(brushes: usize, monsters: usize) -> Value {
    let mut dice = Dice(0x9e37_79b9_7f4a_7c15);
    let mut all = Vec::new();
    for x in 0..28 {
        for z in 0..28 {
            let (x, z) = (x * 512 - 6912, z * 512 - 6912);
            all.push(format!(r#"{{"pos":[{x},-8,{z}],"size":[512,16,512]}}"#));
        }
    }
    while all.len() < brushes {
        let mut at = || dice.within(-7000.0, 7000.0).round();
        let (x, z) = (at(), at());
        let (w, d) = if dice.below(2) == 0 {
            (160, 16)
        } else {
            (16, 160)
        };
        let more = match dice.below(40) {
            0 => r#","is_mover":true,"target_pos":[0,64,0]"#,
            1 => r#","is_door":true"#,
            2 => r#","is_trigger":true"#,
            _ => "",
        };
        all.push(format!(
            r#"{{"pos":[{x},96,{z}],"size":[{w},192,{d}]{more}}}"#
        ));
    }
    let mut things = vec![r#"{"type":"PlayerStart","pos":[0,64,0],"properties":{}}"#.to_string()];
    for i in 0..monsters {
        let at = |v: f64| v.round();
        let (x, z) = (dice.within(-6900.0, 6900.0), dice.within(-6900.0, 6900.0));
        things.push(monster(i, [at(x), 64.0, at(z)]));
    }
    for i in 0..200 {
        let (x, z) = (dice.within(-6900.0, 6900.0), dice.within(-6900.0, 6900.0));
        let kind = if i % 4 == 0 { "Effect" } else { "prop_physics" };
        things.push(format!(
            r#"{{"type":"{kind}","pos":[{x},40,{z}],"properties":{{"name":"P{i}"}}}}"#
        ));
    }
    let doc = format!(
        r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#,
        all.join(","),
        things.join(",")
    );
    fio_json::parse(&doc).unwrap()
}

/// The office map with `monsters` more monsters, beside what it has.
fn office(monsters: usize) -> Value {
    let maps = fio_format::pack_maps::files(&root().join("maps"));
    let map = maps.iter().find(|m| m.ends_with("Office_1970s.json"));
    let text = fio_format::pack_maps::read(map.expect("the office map")).unwrap();
    let mut doc = fio_json::parse_bytes(&text).unwrap();
    let things = doc.as_object_mut().unwrap().get_mut("things").unwrap();
    let things = things.as_array_mut().unwrap();
    let at: Vec<[f64; 3]> = things
        .iter()
        .filter_map(|t| t.get("pos").and_then(Value::as_vec3))
        .collect();
    for i in 0..monsters {
        let [x, y, z] = at[i * at.len() / monsters];
        let m = monster(i, [x + 40.0, y + 40.0, z + 40.0]);
        things.push(fio_json::parse(&m).unwrap());
    }
    doc
}

/// The middle and the worst of `n` calls, in microseconds.
fn time(what: &str, n: usize, mut f: impl FnMut(usize)) {
    let mut took: Vec<f64> = (0..n)
        .map(|i| {
            let t = Instant::now();
            f(i);
            t.elapsed().as_secs_f64() * 1e6
        })
        .collect();
    took.sort_by(f64::total_cmp);
    println!(
        "    {what:<44} {:>10.2} us  (worst {:.1})",
        took[n / 2],
        took[n - 1]
    );
}

pub(crate) fn walls<'a>(s: &'a PlaySession, w: &'a World) -> Walls<'a> {
    Walls {
        world: w,
        solver: &s.solver,
        runtime: PlayRuntime {
            movers: &s.gameplay.state.movers,
            bodies: &s.props.brush_poses,
        },
        meshes: &s.meshes,
        grid: &s.grid,
    }
}

fn way(d: &mut Dice) -> [f64; 3] {
    let (a, y) = (d.within(0.0, std::f64::consts::TAU), d.within(-0.2, 0.2));
    let flat = (1.0 - y * y).sqrt();
    [det::cos(a) * flat, y, det::sin(a) * flat]
}

/// A thing of `kind` comes, as a session's do.
fn come(s: &mut PlaySession, w: &mut World, kind: &str) -> Handle {
    let rec = format!(
        r#"{{"type":"{kind}","pos":[10,40,10],"properties":{{"name":"Passing","id":""}}}}"#
    );
    let rec = fio_json::parse(&rec).unwrap();
    let h = w.add_thing_record(rec.as_object().unwrap());
    s.index.added(w, h);
    h
}

/// And goes again.
fn go(s: &mut PlaySession, w: &mut World, h: Handle) {
    s.index.remove_things(w, &s.write_log, &[h]);
}

fn cost(name: &str, doc: &Value) {
    let mut w = load(doc);
    let mut s = PlaySession::start(&mut w).unwrap();
    s.players[0].vitals.god_mode = true;
    let quiet = TickInput::default();
    for _ in 0..60 {
        s.step(&mut w, &quiet);
        s.step_monster_ai(&mut w);
    }
    let monsters = s.monsters.handles().len();
    println!(
        "{name}: {} brushes, {} things, {monsters} monsters, {} proxies",
        w.brushes.len(),
        w.things.len(),
        s.meshes.proxies.len()
    );
    let from = s.players[0].pos();
    let mut dice = Dice(77);
    let v3 = |p: [f64; 3]| Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32);
    let near = |d: &mut Dice| {
        let r = 400.0;
        std::array::from_fn(|k| from[k] + d.within(-r, r) * if k == 1 { 0.1 } else { 1.0 })
    };
    time("a pellet's ray, 10,000 units", 2000, |_| {
        let (at, d) = (near(&mut dice), way(&mut dice));
        std::hint::black_box(walls(&s, &w).trace(v3(at), v3(d), 10_000.0));
    });
    time("a projectile's tick: in a wall?", 2000, |_| {
        let at = near(&mut dice);
        std::hint::black_box(walls(&s, &w).hold(at));
    });
    time("a projectile's tick: the first wall", 2000, |_| {
        let (at, d) = (near(&mut dice), way(&mut dice));
        std::hint::black_box(walls(&s, &w).first(at, d, 64.0));
    });
    time("a screen aimed at: anything between?", 2000, |_| {
        let (at, d) = (near(&mut dice), way(&mut dice));
        let scene = crate::gui_runtime::Scene {
            world: &w,
            solver: &s.solver,
            movers: &s.gameplay.state.movers,
            portals: &s.portals,
            meshes: &s.meshes,
            rotations: &s.gameplay.state.rotations,
            grid: &s.grid,
            scenery: &s.scenery,
            physics: &s.props,
        };
        std::hint::black_box(crate::gui_runtime::blocked(&scene, None, at, d, 300.0));
    });
    time("the monsters near (a blast, a fire)", 500, |_| {
        let [x, _, z] = near(&mut dice);
        let (lo, hi) = ([x - 300.0, z - 300.0], [x + 300.0, z + 300.0]);
        std::hint::black_box(s.monsters.ai.bodies_in(&mut w, lo, hi));
    });
    // One thing comes and goes: a blast's debris, a dropped weapon.
    let mut gone = Vec::new();
    time("the index: a thing has come", 200, |_| {
        gone.push(come(&mut s, &mut w, "Light"));
    });
    time("the index: a thing has gone", 200, |_| {
        let h = gone.pop().unwrap();
        go(&mut s, &mut w, h);
    });
    // One wall hidden and shown by I/O.
    let wall = (0..w.brushes.len())
        .filter(|&r| !w.brushes.hidden(r))
        .find(|&r| s.grid.row_of(w.brushes.handle(r)).is_some())
        .map(|r| w.brushes.handle(r))
        .unwrap();
    time("the grid: a brush hidden or shown", 60, |i| {
        w.set_brush_field(wall, "hidden", Value::Bool(i % 2 == 0));
        s.grid.sync(&mut w, &s.gameplay.state.movers, &s.solver);
    });
    let at = w.brushes.record(wall).unwrap().get("pos").cloned().unwrap();
    time("the grid: a brush moved", 60, |i| {
        let mut p = at.as_vec3().unwrap();
        p[1] += (i % 2) as f64;
        w.set_brush_field(wall, "pos", Value::vec3(p));
        s.grid.sync(&mut w, &s.gameplay.state.movers, &s.solver);
    });
    w.set_brush_field(wall, "pos", at);
    s.grid.sync(&mut w, &s.gameplay.state.movers, &s.solver);
    // What looks again when things come or go.
    let mut passing = None;
    let mut swap = |s: &mut PlaySession, w: &mut World| match passing.take() {
        None => passing = Some(come(s, w, "Light")),
        Some(h) => go(s, w, h),
    };
    macro_rules! after_a_change {
        ($what:expr, $run:expr) => {{
            let mut took = Vec::new();
            for _ in 0..100 {
                swap(&mut s, &mut w);
                let t = Instant::now();
                #[allow(clippy::redundant_closure_call)]
                ($run)(&mut s, &mut w);
                took.push(t.elapsed().as_secs_f64() * 1e6);
            }
            took.sort_by(f64::total_cmp);
            println!(
                "    {:<44} {:>10.2} us  (worst {:.1})",
                $what, took[50], took[99]
            );
        }};
    }
    after_a_change!(
        "a thing came or went: portals linked",
        |s: &mut PlaySession, w: &mut World| s.portals.rebuild_links(w)
    );
    after_a_change!(
        "a thing came or went: screens listed",
        |s: &mut PlaySession, w: &mut World| {
            s.gui.carriers(w);
        }
    );
    after_a_change!(
        "a thing came or went: a gate's inputs counted",
        |s: &mut PlaySession, w: &mut World| {
            use fio_logic::manager::IoHost;
            s.logic(w).0.count_incoming_connections("x", "", "Input");
        }
    );
    after_a_change!(
        "a thing came or went: Effects' rows",
        |s: &mut PlaySession, w: &mut World| s
            .explosions
            .effects
            .project(w, &mut s.monsters.combat.rng)
    );
    let mut drawn = crate::effect_render::EffectTable::new(0.0);
    after_a_change!(
        "a thing came or went: Effects drawn",
        |s: &mut PlaySession, w: &mut World| {
            drawn.sync(w, Some(&s.explosions.effects), Some(&[]));
        }
    );
    after_a_change!(
        "a thing came or went: props listed",
        |s: &mut PlaySession, w: &mut World| s.pickups.refresh(w, &mut s.players)
    );
    time("a quiet tick: props listed", 200, |_| {
        s.pickups.refresh(&w, &mut s.players)
    });
    after_a_change!(
        "a thing came or went: the streaming's cells",
        |s: &mut PlaySession, w: &mut World| {
            let (at, n) = s.players.positions();
            if let Some(streaming) = s.streaming.as_mut() {
                streaming.tick(w, &mut s.write_log, &at[..n]);
            }
        }
    );
    // Whole ticks. (`LOOP_SPANS=1`: what each stage took, and how often.)
    let spans = std::env::var("LOOP_SPANS").is_ok();
    fio_prof::set_enabled(spans);
    let stages = || {
        if !spans {
            return;
        }
        let mut all: std::collections::BTreeMap<&str, (f64, u32)> = Default::default();
        for s in fio_prof::take().iter().flat_map(|t| &t.spans) {
            let of = all.entry(s.name).or_default();
            *of = (of.0 + (s.end_ns - s.start_ns) as f64 * 1e-3, of.1 + 1);
        }
        let mut all: Vec<_> = all.into_iter().collect();
        all.sort_by(|a, b| b.1 .0.total_cmp(&a.1 .0));
        for (name, (took, n)) in all.iter().take(12) {
            println!("        {name:<40} {took:>10.0} us in {n}");
        }
    };
    for _ in 0..30 {
        s.step(&mut w, &quiet);
        s.step_monster_ai(&mut w);
    }
    fio_prof::take();
    time("a quiet tick", 200, |_| {
        s.step(&mut w, &quiet);
    });
    stages();
    time("a tick in which a thing comes or goes", 200, |_| {
        swap(&mut s, &mut w);
        s.step(&mut w, &quiet);
    });
    stages();
    for (slot, what) in [(1, "shotgun"), (2, "third gun")] {
        s.players[0].arms.give_weapon(slot, true);
        for _ in 0..60 {
            s.step(&mut w, &quiet);
        }
        let mut fire = TickInput::default();
        fire.shoot = true;
        time(&format!("a tick with the {what} fired"), 100, |_| {
            s.players[0].arms.ammo = 50;
            s.players[0].arms.last_shot = -1e9;
            s.step(&mut w, &fire);
        });
        stages();
    }
    // Forty of them in the air.
    time("a tick with 40 projectiles in the air", 100, |_| {
        s.monsters.combat.projectiles.clear();
        for _ in 0..40 {
            let (at, d) = (near(&mut dice), way(&mut dice));
            let v = d.map(|v| v * 900.0);
            s.monsters.combat.projectiles.add(at, v, -1, 0.0, 5.0);
        }
        s.step(&mut w, &quiet);
    });
    stages();
}

#[test]
#[ignore]
fn loop_cost() {
    let maps = std::env::var("LOOP_MAPS").unwrap_or("plain,office".into());
    for name in maps.split(',') {
        let doc = match name {
            "plain" => plain(6000, 800),
            _ => office(800),
        };
        cost(name, &doc);
    }
}

/// What the tick after one thing came, and the tick after one went, cost
/// more than a quiet one, stage by stage, on maps of 100, 800 and 8,192
/// things and on the office map (DATA_LAYOUT.md, "Rows that keep their place"):
/// `cargo test --release -p fio-sim --lib one_passes -- --ignored --nocapture`.
#[test]
#[ignore]
fn one_passes() {
    use std::collections::BTreeMap;
    type Took = BTreeMap<&'static str, Vec<f64>>;
    let middle = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let made = |n: usize| {
        let mut doc = plain((n * 3 / 4).max(784), n / 20);
        // (As many props and lights as make up the number.)
        let things = doc.as_object_mut().unwrap().get_mut("things").unwrap();
        let things = things.as_array_mut().unwrap();
        for i in things.len()..n {
            let (x, z) = ((i % 90) * 140, (i / 90) * 140);
            let kind = if i % 3 == 0 { "Light" } else { "prop_physics" };
            let text = format!(
                r#"{{"type":"{kind}","pos":[{},20,{}],"properties":{{"name":"T{i}"}}}}"#,
                x as f64 - 6300.0,
                z as f64 - 6300.0
            );
            things.push(fio_json::parse(&text).unwrap());
        }
        things.truncate(n);
        doc
    };
    for doc in [made(100), made(800), made(8192), office(0)] {
        let mut w = load(&doc);
        let mut s = PlaySession::start(&mut w).unwrap();
        s.players[0].vitals.god_mode = true;
        let quiet = TickInput::default();
        for _ in 0..240 {
            s.step(&mut w, &quiet);
            s.step_monster_ai(&mut w);
        }
        println!("{} things, {} brushes", w.things.len(), w.brushes.len());
        fio_prof::set_enabled(true);
        for kind in ["Light", "prop_physics", "Monster"] {
            // By what passed, and which of two ticks it was: the physics and
            // the AI run in every second one.
            let mut took: [[Took; 2]; 3] = Default::default();
            let mut passing = None;
            for i in 0..500 {
                let at = [1, 0, 2, 0, 0][i % 5];
                fio_prof::take();
                let from = Instant::now();
                match at {
                    1 => passing = Some(come(&mut s, &mut w, kind)),
                    2 => go(&mut s, &mut w, passing.take().unwrap()),
                    _ => {}
                }
                let us = |from: Instant| from.elapsed().as_secs_f64() * 1e6;
                let changed = us(from);
                let from = Instant::now();
                s.step(&mut w, &quiet);
                s.step_monster_ai(&mut w);
                let mut one: BTreeMap<&str, f64> = BTreeMap::new();
                one.insert("(the change itself)", changed);
                one.insert("(the whole tick)", us(from));
                for span in fio_prof::take().iter().flat_map(|t| &t.spans) {
                    *one.entry(span.name).or_default() +=
                        (span.end_ns - span.start_ns) as f64 * 1e-3;
                }
                for (name, us) in one {
                    took[at][i % 2].entry(name).or_default().push(us);
                }
            }
            println!("  {kind}: us in a quiet tick, when it came, when it went (the worst)");
            let names: std::collections::BTreeSet<&str> = took
                .iter()
                .flatten()
                .flat_map(|t| t.keys().copied())
                .collect();
            for name in names {
                // The mean of the two ticks' middles.
                let [a, b, c] = took.each_mut().map(|two| {
                    let of = two.iter_mut().map(|t| t.get_mut(name).map_or(0.0, middle));
                    of.sum::<f64>() / 2.0
                });
                let last = |t: &Took| t.get(name).map_or(0.0, |v| v[v.len() - 1]);
                let worst = took[1..].iter().flatten().map(last).fold(0.0, f64::max);
                if (b - a).max(c - a) > 0.5 || worst > 100.0 {
                    println!("    {name:<34} {a:>9.2} {b:>9.2} {c:>9.2} ({worst:.1})");
                }
            }
        }
        fio_prof::set_enabled(false);
        // The World's own row, the first of the map's and the last.
        for (what, at) in [("first", 1), ("last", usize::MAX)] {
            let mut took = Vec::new();
            for _ in 0..200 {
                let row = at.min(w.things.len() - 1);
                let rec = w.thing_record(row);
                let h = w.things.handle(row);
                let from = Instant::now();
                w.remove_thing(h);
                took.push(from.elapsed().as_secs_f64() * 1e6);
                w.insert_thing_record_at(row, &rec);
            }
            println!(
                "  World::remove_thing, the {what}: {:.2} us",
                middle(&mut took)
            );
        }
    }
}

/// What is still read again when any thing comes or goes: every portal's row
/// and every Effect's, among 8,192 things; beside it, only finding each one's
/// row again (DATA_LAYOUT.md, "Rows that keep their place"):
/// `cargo test --release -p fio-sim --lib rows_read_again -- --ignored --nocapture`.
#[test]
#[ignore]
fn rows_read_again() {
    for n in [2usize, 16, 64, 256] {
        let things = (0..8192).map(|i| {
            let kind = match i {
                _ if i >= 2 * n => r#"light","properties":{"#.to_string(),
                _ if i % 2 == 0 => r#"effect","properties":{"effect_type":"FIRE","#.to_string(),
                _ => {
                    // In pairs, each leading to the other.
                    let to = ((i / 2) ^ 1) * 2 + 1;
                    format!(r#"portal","properties":{{"portal_target":"T{to}","#)
                }
            };
            format!(r#"{{"pos":[{i},0,0],"type":"{kind}"name":"T{i}"}}}}"#)
        });
        let things: Vec<String> = things.collect();
        let doc = format!(
            r#"{{"version":5,"brushes":[],"things":[{}]}}"#,
            things.join(",")
        );
        let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
        let lamp = w.thing_record(8191);
        let mut portals = crate::portals::Portals::default();
        let mut effects = crate::explosions::effects::EffectStore::default();
        let mut rng = fio_ai::rng::PyRandom::new(1);
        portals.rebuild_links(&w);
        effects.project(&w, &mut rng);
        assert_eq!((portals.rows.len(), effects.rows.len()), (n, n));
        let mut took: [Vec<f64>; 3] = Default::default();
        for i in 0..400 {
            if i % 2 == 0 {
                w.add_thing_record(&lamp);
            } else {
                w.remove_thing(w.things.handle(w.things.len() - 1));
            }
            let us = |from: Instant| from.elapsed().as_secs_f64() * 1e6;
            let from = Instant::now();
            portals.rebuild_links(&w);
            took[0].push(us(from));
            let from = Instant::now();
            effects.project(&w, &mut rng);
            took[1].push(us(from));
            let from = Instant::now();
            for r in &portals.rows {
                std::hint::black_box(w.things.row(r.handle));
            }
            took[2].push(us(from));
        }
        let [links, rows, found] = took.map(|mut v| {
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        });
        println!(
            "{n:>4} of each: portals {links:6.2} us, Effects {rows:6.2}, only found {found:6.2}"
        );
    }
}

/// The nanoseconds of the best of many calls, each `n` times over.
fn best(n: u32, mut f: impl FnMut()) -> f64 {
    let once = (0..200).map(|_| {
        let from = Instant::now();
        (0..n).for_each(|_| f());
        from.elapsed().as_secs_f64() * 1e9 / f64::from(n)
    });
    once.fold(f64::INFINITY, f64::min)
}

/// The loops over dense rows that stay in a tick (DATA_LAYOUT, "Loops that
/// remain"), beside what would replace them, by how many rows there are.
#[test]
#[ignore]
fn loops_that_stay() {
    use fio_world::fasthash::FastMap;
    use std::collections::BinaryHeap;
    use std::hint::black_box;
    println!("ns a call, the best of 200: the loop | the other way");
    for n in [10usize, 50, 125, 500, 2000, 10_000] {
        let mut dice = Dice(7 + n as u64);
        let at: Vec<[f64; 3]> = (0..n)
            .map(|_| [0; 3].map(|_| dice.within(-8000.0, 8000.0)))
            .collect();
        // Where a GUI's carrier stands, against the player.
        let rows: Vec<([f64; 3], f64, u32, bool)> =
            at.iter().map(|&p| (p, 80.0, 0, false)).collect();
        let walk = best(20, || {
            let me = black_box([10.0, 20.0, 30.0]);
            let near = rows.iter().filter(|r| {
                let d = [0, 1, 2].map(|k| r.0[k] - me[k]);
                let limit = 128.0 + r.1;
                r.2 == 0 && d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= limit * limit
            });
            black_box(near.count());
        });
        let mut cells: FastMap<(i64, i64), Vec<u32>> = FastMap::default();
        for (i, p) in at.iter().enumerate() {
            let c = |v: f64| (v / 512.0).floor() as i64;
            for x in -1..=1 {
                for z in -1..=1 {
                    let cell = (c(p[0]) + x, c(p[2]) + z);
                    cells.entry(cell).or_default().push(i as u32);
                }
            }
        }
        let filed = best(20, || {
            let me = black_box([10.0f64, 20.0, 30.0]);
            let cell = (
                (me[0] / 512.0).floor() as i64,
                (me[2] / 512.0).floor() as i64,
            );
            let here = cells.get(&cell).map_or(&[][..], |c| c);
            let near = here.iter().filter(|&&i| {
                let d = [0, 1, 2].map(|k| rows[i as usize].0[k] - me[k]);
                d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= 208.0 * 208.0
            });
            black_box(near.count());
        });
        // Triggers that wait for the use key, against the player: a row as
        // large as fio-logic's (`trigger_table::Row`), found by its number.
        struct Use {
            centre: [f64; 3],
            radius: f64,
            moves: bool,
            _rest: [u64; 14],
        }
        let used: Vec<Use> = at
            .iter()
            .map(|&centre| Use {
                centre,
                radius: 96.0,
                moves: false,
                _rest: [0; 14],
            })
            .collect();
        let uses: Vec<u32> = (0..n as u32).collect();
        let hit = |i: u32, me: [f64; 3]| {
            let row = &used[i as usize];
            let d = [0, 1, 2].map(|k| row.centre[k] - me[k]);
            !row.moves && d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= row.radius * row.radius
        };
        let prompt = best(20, || {
            let me = black_box([10.0, 20.0, 30.0]);
            black_box(uses.iter().find(|&&i| hit(i, me)));
        });
        let prompt_filed = best(20, || {
            let me = black_box([10.0f64, 20.0, 30.0]);
            let cell = (
                (me[0] / 512.0).floor() as i64,
                (me[2] / 512.0).floor() as i64,
            );
            let here = cells.get(&cell).map_or(&[][..], |c| c);
            black_box(here.iter().find(|&&i| hit(i, me)));
        });
        // A step of the triggers' schedule: polled every quarter second.
        let mut left: Vec<(f64, bool)> = (0..n).map(|i| ((i % 3) as f64 * 0.1, false)).collect();
        let advance = best(20, || {
            for (elapsed, due) in &mut left {
                *elapsed += 0.1;
                *due = *elapsed + 1e-9 >= 0.25;
                if *due {
                    *elapsed %= 0.25;
                }
            }
            black_box(&left);
        });
        let mut clock = 0u64;
        let mut heap: BinaryHeap<std::cmp::Reverse<(u64, u32)>> = (0..n as u32)
            .map(|i| std::cmp::Reverse((u64::from(i % 3), i)))
            .collect();
        let queued = best(20, || {
            clock += 1;
            while heap.peek().is_some_and(|d| d.0 .0 <= clock) {
                let std::cmp::Reverse((_, i)) = heap.pop().expect("one is due");
                heap.push(std::cmp::Reverse((clock + 2 + u64::from(i & 1), i)));
            }
            black_box(&heap);
        });
        println!(
            "{n:>6}: GUI carriers {walk:>8.0} | by cell {filed:>6.0}    \
             use prompt {prompt:>8.0} | by cell {prompt_filed:>6.0}    \
             trigger schedule {advance:>8.0} | a queue {queued:>8.0}"
        );
    }
    let maps = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../maps");
    let mut most: Vec<(usize, String)> = Vec::new();
    for map in fio_format::pack_maps::files(&maps) {
        let doc = fio_json::parse_bytes(&fio_format::pack_maps::read(&map).unwrap()).unwrap();
        let brushes = doc.get("brushes").and_then(Value::as_array);
        let used = brushes
            .into_iter()
            .flatten()
            .filter_map(Value::as_object)
            .filter(|b| {
                b.get("is_trigger").is_some_and(Value::truthy)
                    && fio_logic::triggers::trigger_activation(b) == "use"
            });
        most.push((
            used.count(),
            map.file_stem().unwrap().to_string_lossy().into(),
        ));
    }
    most.sort();
    println!(
        "use triggers in the shipped maps, the most: {:?}",
        most.iter().rev().take(3).collect::<Vec<_>>()
    );
    // The gravity volumes' blends and the portals' tick, as the session does
    // them.
    for n in [1usize, 2, 8, 40, 200] {
        let mut brushes = vec![r#"{"name":"floor","pos":[0,-8,0],"size":[4096,16,4096]}"#.into()];
        let mut things = vec![
            r#"{"type":"playerstart","pos":[0,40,0],"properties":{"primary":true}}"#.to_string(),
        ];
        for i in 0..n {
            let x = 3000 + 200 * i;
            brushes.push(format!(r#"{{"name":"g{i}","pos":[{x},100,0],"size":[64,64,64],"is_gravity_volume":true,"gravity_enabled":true,"gravity_direction":"up"}}"#));
            for (me, to, z) in [("a", "b", 0), ("b", "a", 900)] {
                things.push(format!(r#"{{"type":"portal","pos":[{x},100,{z}],"properties":{{"name":"{me}{i}","portal_target":"{to}{i}","width":64,"height":96,"active":true}}}}"#));
            }
        }
        let text = format!(
            r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#,
            brushes.join(","),
            things.join(",")
        );
        let mut w = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
        let mut s = PlaySession::start(&mut w).unwrap();
        (0..60).for_each(|_| s.tick_on(&mut w));
        let blends = best(20, || {
            let gravity = &mut s.gameplay.state.gravity;
            gravity.update(1.0 / 60.0, &s.grid, &w, &s.solver);
        });
        fio_prof::set_enabled(true);
        fio_prof::take();
        (0..400).for_each(|_| s.tick_on(&mut w));
        let spans = fio_prof::take();
        fio_prof::set_enabled(false);
        let of = spans
            .iter()
            .flat_map(|t| &t.spans)
            .filter(|s| s.name == "portals");
        let mut took: Vec<u64> = of.map(|s| s.end_ns - s.start_ns).collect();
        took.sort_unstable();
        println!(
            "{n:>6} gravity volumes: {blends:>6.0} ns    {n:>4} pairs of portals, a tick: {:>7} ns",
            took[took.len() / 2]
        );
        s.stop(&mut w);
    }
}

/// What the monsters' stages cost by how many monsters there are (`MANY`:
/// 10, 100, 800 and 3,000):
/// `cargo test --release -p fio-sim --lib monster_cost -- --ignored --nocapture`.
#[test]
#[ignore]
fn monster_cost() {
    use fio_nav::{LinkKind, Navigation};
    let many = std::env::var("MANY").unwrap_or("10,100,800,3000".into());
    // Microseconds a tick of each span, over `ticks` of them.
    let spans = |s: &mut PlaySession, w: &mut World, ticks: usize, names: [&str; 2]| {
        let mut sums = [0.0; 2];
        fio_prof::set_enabled(true);
        let _ = fio_prof::take();
        for _ in 0..ticks {
            s.step(w, &TickInput::default());
            s.step_monster_ai(w);
            for span in fio_prof::take().iter().flat_map(|t| &t.spans) {
                for (sum, name) in sums.iter_mut().zip(names) {
                    if span.name == name {
                        *sum += (span.end_ns - span.start_ns) as f64 * 1e-3 / ticks as f64;
                    }
                }
            }
        }
        fio_prof::set_enabled(false);
        sums
    };
    for n in many.split(',').map(|n| n.parse::<usize>().unwrap()) {
        println!("{n} monsters");
        let start = |more: &str| {
            let mut doc = plain(0, n);
            let things = doc.as_object_mut().unwrap().get_mut("things").unwrap();
            let own = fio_json::parse(&format!("{{{more}}}")).unwrap();
            for t in things.as_array_mut().unwrap().iter_mut() {
                let t = t.as_object_mut().unwrap();
                if t.get("type").and_then(Value::as_str) == Some("Monster") {
                    let p = t.get_mut("properties").unwrap().as_object_mut().unwrap();
                    for (k, v) in own.as_object().unwrap().iter() {
                        p.insert(k, v.clone());
                    }
                }
            }
            let mut w = load(&doc);
            let mut s = PlaySession::start(&mut w).unwrap();
            s.players[0].vitals.god_mode = true;
            (s, w)
        };
        let (mut s, mut w) = start(r#""wake_on_sight":false,"triggered":true"#);
        s.gunfire.targets.refresh(&w);
        time("Targets::refresh, nothing changed", 500, |_| {
            s.gunfire.targets.refresh(&w);
        });
        time("Targets::living, all of them", 500, |_| {
            let living = s.gunfire.targets.living(&w);
            std::hint::black_box(living.map(|t| t.radius).sum::<f64>());
        });
        let mut dice = Dice(5);
        time("push_monsters_from_exit", 500, |_| {
            let (x, z) = (dice.within(-6900.0, 6900.0), dice.within(-6900.0, 6900.0));
            let (lo, hi) = ([x - 40.0, 0.0, z - 40.0], [x + 40.0, 128.0, z + 40.0]);
            let portal = w.things.handle(0);
            s.push_monsters_from_exit(&mut w, portal, lo, hi, [0.0; 3]);
        });
        let takes = r#""wake_on_sight":false,"non_hostile":true,"takes_health":true"#;
        for (what, hurt) in [("whole", false), ("hurt", true)] {
            let (mut s, mut w) = start(takes);
            if hurt {
                for h in s.monsters.handles().to_vec() {
                    crate::pickups::set_property(
                        &mut w,
                        &mut s.write_log,
                        h,
                        "health",
                        Value::Int(9),
                    );
                }
            }
            spans(&mut s, &mut w, 30, ["", ""]);
            let [props, _] = spans(&mut s, &mut w, 200, ["props", ""]);
            println!(
                "    {:<44} {props:>10.2} us a tick",
                format!("monsters_take, all of them {what}")
            );
        }
        let mut nav = Navigation::default();
        let mut ids = fio_format::ids::SeqUuids::default();
        let m = &mut nav.meshes[0];
        let nodes: Vec<String> = (0..64)
            .map(|i| {
                let at = |k: i32| f64::from(k) * 1600.0 - 5600.0;
                m.add_node([at(i % 8), 0.0, at(i / 8)], &mut ids)
            })
            .collect();
        for i in 0..64 {
            for to in [(i % 8 < 7).then_some(i + 1), (i < 56).then_some(i + 8)] {
                if let Some(to) = to {
                    let id = m.add_link(&nodes[i], &nodes[to], &mut ids).unwrap();
                    m.link_mut(&id).unwrap().kind = LinkKind::Walk;
                }
            }
        }
        let (mut s, mut w) = start(r#""wake_on_sight":false,"non_hostile":true"#);
        for (i, h) in s.monsters.handles().to_vec().into_iter().enumerate() {
            let to = format!("{} 0 {}", (i % 13) * 900 - 5400, (i % 11) * 1000 - 5000);
            crate::pickups::set_property(&mut w, &mut s.write_log, h, "walk_to", Value::Str(to));
        }
        s.set_navigation(&mut w, Some(std::sync::Arc::new(nav)));
        spans(&mut s, &mut w, 30, ["", ""]);
        let [tick, ai] = spans(&mut s, &mut w, 200, ["ai: alerts", "monster ai"]);
        println!(
            "    {:<44} {tick:>10.2} us a tick",
            "nav_tick (and the alerts)"
        );
        println!(
            "    {:<44} {ai:>10.2} us a tick",
            "monsters going by a mesh"
        );
    }
}

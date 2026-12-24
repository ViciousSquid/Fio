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
//! And of monsters the batch has not, each ticked on its own (not among all
//! the scenes: name them):
//!
//! * `patrol`: the maze, nobody hostile, all walking round PathNodes;
//! * `told`: the maze, nobody hostile, each told where to walk;
//! * `supplies`: the battle with few shots each, and pickups to fetch;
//! * `arms`: the battle with inventories, weapons and keys;
//! * `named`: the battle, each after one it was told to fight.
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
    workspace_root().canonicalize().unwrap()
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

const LONE: [&str; 5] = ["patrol", "told", "supplies", "arms", "named"];

fn text(s: String) -> Value {
    Value::Str(s)
}

/// A scene of [`LONE`]: another one's, its monsters with more to do.
fn lone(name: &str, n: usize) -> Value {
    let fights = !matches!(name, "patrol" | "told");
    let mut doc = scene(if fights { "battle" } else { "maze" }, n);
    let things = list(&mut doc, "things");
    let start = things.iter().find(|t| is(t, "playerstart")).unwrap();
    let start = start.clone();
    let mut names = Vec::new();
    for t in things.iter().filter(|t| is(t, "monster")) {
        let p = t.get("properties").unwrap();
        names.push(p.get("name").and_then(Value::as_str).unwrap().to_string());
    }
    let node = |i: usize| format!("Node_{}", i % 64);
    let monsters = things.iter_mut().filter(|t| is(t, "monster"));
    for (i, m) in monsters.enumerate() {
        let mut say = |key: &str, to: Value| set(m, key, to);
        let yes = || Value::Bool(true);
        match name {
            "patrol" => {
                say("non_hostile", yes());
                say("patrol", yes());
                say("patrol_target", text(node(i)));
                let mode = ["loop", "ping_pong", "once"][i % 3];
                say("patrol_mode", text(mode.into()));
            }
            "told" => {
                say("non_hostile", yes());
                let (x, z) = place(n - 1 - i, n, 3000.0);
                say("walk_to", text(format!("{x} 96 {z}")));
            }
            "supplies" => {
                say("limited_ammo", yes());
                say("ammo", Value::Int(3 + (i % 5) as i64));
                for key in ["seeks_pickups", "takes_health", "takes_ammo"] {
                    say(key, yes());
                }
            }
            "arms" => {
                for key in ["inventory_enabled", "uses_weapons", "takes_keys"] {
                    say(key, yes());
                }
                say("limited_ammo", Value::Bool(i % 2 == 0));
                let mut held = fio_json::Map::new();
                held.insert("gun1", Value::Int(1));
                if i % 3 == 0 {
                    held.insert("gun2", Value::Int(1));
                }
                say("inventory", Value::Object(held));
            }
            _ => say("target_name", text(names[(i * 7 + 400) % n].clone())),
        }
    }
    let mut put_down = |kind: &str, i: usize, at: [f64; 3], says: &[(&str, Value)]| {
        let mut t = start.clone();
        t.as_object_mut().unwrap().insert("type", text(kind.into()));
        let p = t.as_object_mut().unwrap().get_mut("properties").unwrap();
        let mut own = fio_json::Map::new();
        own.insert("type", text(kind.into()));
        own.insert("id", id(0xf, i));
        for (key, to) in says {
            own.insert(*key, to.clone());
        }
        *p = Value::Object(own);
        put(&mut t, at);
        things.push(t);
    };
    for i in 0..if name == "patrol" { 64 } else { 0 } {
        let (x, z) = place(i, 64, 3000.0);
        let says = [
            ("name", text(node(i))),
            ("next_node", text(node(i + 1))),
            ("radius", Value::Float(96.0)),
            ("speed", Value::Float(1.0 + (i % 3) as f64 * 0.25)),
            ("wait_time", Value::Float((i % 4) as f64 * 0.2)),
        ];
        put_down("path_node", i, [x, 96.0, z], &says);
    }
    for i in 0..if matches!(name, "supplies" | "arms") {
        200
    } else {
        0
    } {
        let (x, z) = place(i, 200, 3200.0);
        let kind = ["health", "ammo", "key", "item"][i % 4];
        let says = [
            ("name", text(format!("Pickup_{i}"))),
            ("physics_enabled", Value::Bool(false)),
            ("collect_enabled", Value::Bool(true)),
            ("collect_type", text(kind.into())),
            ("collect_item", text("gun2".into())),
            ("collect_value", Value::Int(20)),
            ("collect_respawns", Value::Bool(true)),
            ("collect_respawn_time", Value::Float(3.0)),
        ];
        put_down("prop", i, [x, 40.0, z], &says);
    }
    doc
}

fn scene(name: &str, n: usize) -> Value {
    if LONE.contains(&name) {
        return lone(name, n);
    }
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
        let mut doc = read("tests/diff/fixtures/maps/BigWorld_streaming_test.json");
        let things = list(&mut doc, "things");
        let monster = things.iter().find(|t| is(t, "monster")).unwrap().clone();
        things.retain(|t| !is(t, "monster"));
        for i in 0..n {
            let (x, z) = place(i, n, 14_000.0);
            things.push(one(&monster, i, [x, 260.0, z], true));
        }
        return doc;
    }
    let mut doc = read("tests/diff/maps/Monster_Arena_8x128.json");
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
            &mut read("tests/diff/fixtures/maps/BigWorld_streaming_test.json"),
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

/// What an object is in the running world, from the columns that hold it.
mod view {
    use super::*;
    use fio_world::store::thing_flags::PARKED_OFF;
    use fio_world::World;

    fn says(m: &fio_json::Map, key: &str) -> bool {
        m.get(key).is_some_and(Value::truthy)
    }
    /// Hidden, disabled, tier, parked, parked as a thing is.
    pub fn thing(w: &World, r: usize) -> (bool, bool, u8, bool, bool) {
        let t = &w.things;
        let off = t.flags[r] & PARKED_OFF != 0;
        (
            t.hidden(r),
            t.disabled(r),
            t.tier_of(r),
            t.is_parked(r),
            off,
        )
    }
    /// What the map or the session says of `hidden` and `disabled`.
    pub fn thing_itself(w: &World, r: usize) -> (bool, bool) {
        let p = &w.things.props[r];
        (says(p, "hidden"), says(p, "disabled"))
    }
    pub fn brush(w: &World, r: usize) -> (bool, bool) {
        (w.brushes.hidden(r), w.brushes.is_parked(r))
    }
    pub fn brush_itself(w: &World, r: usize) -> bool {
        says(&w.brushes.records[r], "hidden")
    }
}

/// The same facts of a world whichever tree it is of.
mod facts {
    use super::*;
    use fio_world::World;
    use std::fmt::Write;
    use std::hash::{Hash, Hasher};

    pub fn hash(of: &impl Hash) -> u64 {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        of.hash(&mut h);
        h.finish()
    }
    fn own(m: &fio_json::Map) -> fio_json::Map {
        let mut own = m.clone();
        own.retain(|k, _| {
            let streams = k.starts_with("_bw_") || matches!(k, "bw_active" | "_sim_tier");
            !streams && !matches!(k, "hidden" | "disabled")
        });
        own
    }
    /// The test's own number (`Run::end`), as the newer tree defines it.
    pub fn end(w: &World) -> u64 {
        let mut hash = std::collections::hash_map::DefaultHasher::new();
        for r in 0..w.things.len() {
            format!("{:?}", own(&w.things.props[r])).hash(&mut hash);
            let (hidden, disabled, tier, ..) = view::thing(w, r);
            (hidden, disabled, tier).hash(&mut hash);
            w.things.pos[r].to_array().map(f64::to_bits).hash(&mut hash);
        }
        hash.finish()
    }
    /// One line a thing. `records`: of the parked ones too (from the disk,
    /// they may be away).
    pub fn thing(w: &World, r: usize, records: bool) -> String {
        let is = view::thing(w, r);
        let mut s = format!("{} {is:?} {:?}", w.things.ids[r], w.things.pos[r]);
        if records || !is.3 {
            let p = own(&w.things.props[r]);
            write!(
                s,
                " {:?} {p:?} {:?}",
                view::thing_itself(w, r),
                w.things.io[r]
            )
            .unwrap();
        }
        s
    }
    pub fn brush(w: &World, r: usize, records: bool) -> String {
        let mut s = format!("{} {:?}", w.brushes.ids[r], view::brush(w, r));
        if records {
            let b = own(&w.brushes.records[r]);
            write!(s, " {:?} {b:?}", view::brush_itself(w, r)).unwrap();
        }
        s
    }
    pub fn things(w: &World, records: bool) -> u64 {
        let all: Vec<u64> = (0..w.things.len())
            .map(|r| hash(&thing(w, r, records)))
            .collect();
        hash(&all)
    }
    pub fn brushes(w: &World, records: bool) -> u64 {
        let all: Vec<u64> = (0..w.brushes.len())
            .map(|r| hash(&brush(w, r, records)))
            .collect();
        hash(&all)
    }
    /// What a renderer is given.
    pub fn drawn(f: &Frame) -> u64 {
        let e = &f.entities;
        let rows: Vec<_> = (0..e.count())
            .map(|r| {
                let look = (
                    e.hidden(r),
                    e.class_bits(r),
                    e.sprite_key(r),
                    e.model_recipe_id(r),
                );
                // (`+ 0.0`: a row whose light offset is nothing has that added
                // when it is resolved, which makes `-0.0` a `0.0`.)
                let at = e.pos(r).map(|v| (v + 0.0).to_bits());
                let at = (at, e.monster_angle(r).to_bits());
                let alpha = (e.render_alpha(r).to_bits(), e.sprite_wound(r).to_bits());
                (look, at, alpha, e.model_base_matrix(r).map(f32::to_bits))
            })
            .collect();
        let seen: Vec<usize> = e.visible_slots().collect();
        let alerts: Vec<_> = e.alerts().collect();
        hash(&(format!("{:?}", f.brushes.rows()), rows, seen, alerts))
    }
}

/// A span's time less that of the spans inside it, by name.
fn alone(spans: &[fio_prof::Span], into: &mut BTreeMap<&'static str, f64>) {
    let mut order: Vec<_> = spans.iter().collect();
    order.sort_by_key(|s| (s.start_ns, s.depth));
    let mut open: Vec<&fio_prof::Span> = Vec::new();
    for s in order {
        while open.last().is_some_and(|o| o.depth >= s.depth) {
            open.pop();
        }
        let ms = (s.end_ns - s.start_ns) as f64 * 1e-6;
        *into.entry(s.name).or_default() += ms;
        if let Some(o) = open.last() {
            *into.entry(o.name).or_default() -= ms;
        }
        open.push(s);
    }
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
    /// Everything, the brushes and what the map says of the parked included.
    facts: [u64; 2],
    /// Tick, cost, stages, each stage less those inside it.
    ticks: Vec<(
        u64,
        f64,
        BTreeMap<&'static str, f64>,
        BTreeMap<&'static str, f64>,
    )>,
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
        facts: [0; 2],
        ticks: Vec::new(),
    };
    // `TRACE`: a file of a line a tick, a hash a kind of fact. `DUMP`: the
    // tick after which every object is written there whole.
    let trace = std::env::var("TRACE").ok();
    let dump: Option<u64> = std::env::var("DUMP").ok().map(|t| t.parse().unwrap());
    let disk = std::env::var_os("DISK").is_some();
    let pace = std::env::var_os("PACE").is_some();
    let mut last = None;
    let mut lines = String::new();
    fio_prof::set_enabled(stages);
    let _ = fio_prof::take();
    for i in 0..ticks {
        // (`PACE`: a tick starts 1/60 s after the one before, as in Play: the
        // disk has the time between them.)
        if let (true, Some(at)) = (pace, last) {
            let next: Instant = at + std::time::Duration::from_secs_f64(1.0 / 60.0);
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        last = Some(Instant::now());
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
        // (Fallen out of the map, the player starts again for one tick.)
        if crosses && std::env::var_os("JUMPS").is_some() {
            let ([x, z], at) = (crossing(i, ends), s.players[0].body.pos);
            if (at.x - x).abs().max((at.z - z).abs()) > 100.0 {
                eprintln!("JUMP {name} {i} {at:?}");
            }
        }
        PlaySession::publish(&w, Some(&s), &mut frame);
        let drawn = t.elapsed();
        s.step_monster_ai(&mut w);
        let all = t.elapsed();
        let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
        out.cost
            .push([ms(logic), ms(drawn - logic), ms(all - drawn)]);
        let sounds = s.take_sounds();
        if trace.is_some() && dump.is_none() {
            let p = &s.players[0];
            let player = facts::hash(&format!("{:?} {:?}", p.body, p.vitals));
            let whole = i % 100 == 99 && !disk;
            lines += &format!(
                "{i} things {:016x} brushes {:016x} player {player:016x} drawn {:016x} sounds {:016x}\n",
                facts::things(&w, !disk),
                facts::brushes(&w, whole),
                facts::drawn(&frame),
                facts::hash(&format!("{sounds:?}")),
            );
        }
        if dump == Some(i) {
            for r in 0..w.things.len() {
                lines += &format!("{}\n", facts::thing(&w, r, !disk));
            }
            for r in 0..w.brushes.len() {
                lines += &format!("{}\n", facts::brush(&w, r, !disk));
            }
            let e = &frame.entities;
            for r in 0..e.count() {
                let look = (e.hidden(r), e.class_bits(r), e.pos(r), e.monster_angle(r));
                let fine = (e.render_alpha(r), e.sprite_wound(r), e.model_base_matrix(r));
                let id = |k: i32| usize::try_from(k).ok();
                let sprite = id(e.sprite_key(r)).and_then(|k| e.sprite_recipes().get(k));
                let model = id(e.model_recipe_id(r)).and_then(|k| e.model_recipes().get(k));
                lines += &format!(
                    "drawn {} {} {look:?} {fine:?} key {} {sprite:?} model {} {model:?}\n",
                    w.things.ids[r],
                    w.things.kind[r],
                    e.sprite_key(r),
                    e.model_recipe_id(r),
                );
            }
            lines += &format!(
                "seen {:?} {:?}\n",
                e.visible_slots().collect::<Vec<_>>(),
                e.alerts().collect::<Vec<_>>()
            );
            for (r, row) in frame.brushes.rows().iter().enumerate() {
                lines += &format!("drawn brush {} {row:?}\n", w.brushes.ids[r]);
            }
        }
        if stages {
            let mut now = BTreeMap::new();
            let mut own = BTreeMap::new();
            for t in fio_prof::take() {
                // (This thread's: the others work inside its stages.)
                if t.spans.iter().any(|s| s.name == "tick") {
                    alone(&t.spans, &mut own);
                    for s in t.spans {
                        *now.entry(s.name).or_default() += (s.end_ns - s.start_ns) as f64 * 1e-6;
                    }
                }
            }
            for (stage, ms) in &now {
                *out.stages.entry(stage).or_default() += ms;
            }
            if i >= 30 {
                out.ticks.push((i, ms(all), now.clone(), own));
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
    out.end = facts::end(&w);
    out.facts = [facts::things(&w, true), facts::brushes(&w, true)];
    for r in 0..w.things.len() {
        let dead = w.things.props[r].get("dead").is_some_and(Value::truthy);
        out.alive += usize::from(&*w.things.kind[r] == "monster" && !dead);
    }
    if let Some(path) = trace {
        let [t, b] = out.facts;
        lines += &format!("end {:016x} things {t:016x} brushes {b:016x}\n", out.end);
        std::fs::write(path, lines).unwrap();
    }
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
            let [t, b] = r.facts;
            println!("    facts: things {t:016x} brushes {b:016x}");
            // The ticks that switched cells, and the dearest of all.
            let crossed = r
                .ticks
                .iter()
                .filter(|t| t.2.contains_key("cells switched"));
            let mut crossed: Vec<f64> = crossed.map(|t| t.1).collect();
            crossed.sort_by(f64::total_cmp);
            if !crossed.is_empty() {
                let sum: f64 = crossed.iter().sum();
                println!(
                    "    crossing: {} ticks, mean {:.3} median {:.3} worst {:.3} ms",
                    crossed.len(),
                    sum / crossed.len() as f64,
                    crossed[crossed.len() / 2],
                    crossed[crossed.len() - 1]
                );
            }
            // `RAW`: a folder of a file a scene, a line a tick: the tick, its
            // cost, each stage and the stage less those inside it.
            if let Ok(to) = std::env::var("RAW") {
                let mut raw = String::new();
                for (i, ms, all, own) in &r.ticks {
                    raw += &format!("{i}\t{ms:.4}");
                    for (stage, ms) in all {
                        raw += &format!("\t{stage}={ms:.4}/{:.4}", own[stage]);
                    }
                    raw.push('\n');
                }
                std::fs::write(format!("{to}/{name}.tsv"), raw).unwrap();
            }
            let mut dearest: Vec<_> = r.ticks.iter().collect();
            dearest.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (i, ms, all, own) in dearest.into_iter().take(8) {
                let mut by: Vec<_> = all.iter().collect();
                by.sort_by(|a, b| b.1.total_cmp(a.1));
                let by = by
                    .iter()
                    .take(24)
                    .map(|(s, ms)| format!("{s} {ms:.3}/{:.3}", own[*s]));
                println!(
                    "    dear {i}: {ms:.3} ms: {}",
                    by.collect::<Vec<_>>().join(", ")
                );
            }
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
            Some(_) => {
                let file = root().join("maps").join(name);
                fio_json::parse_bytes(&std::fs::read(file).unwrap()).unwrap()
            }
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
/// The facts differ when one object's state does, and not for the
/// streaming's own keys. (`--ignored`.)
#[test]
#[ignore]
fn the_facts_tell_one_change() {
    let mut w = load_world_doc(&scene("spread", 300)).unwrap();
    let mut s = PlaySession::start_in(&mut w, &root()).unwrap();
    for i in 0..60 {
        s.step(&mut w, &input(i));
        s.step_monster_ai(&mut w);
    }
    let all = |w: &fio_world::World| {
        (
            facts::end(w),
            facts::things(w, true),
            facts::brushes(w, true),
        )
    };
    let was = all(&w);
    let find = |w: &fio_world::World, parked: bool| {
        let is = |&r: &usize| &*w.things.kind[r] == "monster" && view::thing(w, r).3 == parked;
        w.things.handle((0..w.things.len()).find(is).unwrap())
    };
    let (live, parked) = (find(&w, false), find(&w, true));
    let tell = |what: &str, w: &fio_world::World| {
        let now = all(w);
        println!(
            "{what}: end {} things {} brushes {}",
            now.0 != was.0,
            now.1 != was.1,
            now.2 != was.2
        );
    };
    tell("nothing", &w);
    for (h, name) in [(live, "live"), (parked, "parked")] {
        for key in ["hidden", "disabled", "health", "bw_active"] {
            let r = w.things.row(h).unwrap();
            let (before, flags) = (w.things.props[r].clone(), w.things.flags[r]);
            let to = if key == "health" {
                Value::Int(7)
            } else {
                Value::Bool(true)
            };
            w.set_thing_property(h, key, to);
            tell(&format!("{name} monster's record {key}"), &w);
            w.things.props[r] = before;
            w.things.flags[r] = flags;
        }
        let r = w.things.row(h).unwrap();
        let at = w.things.pos[r];
        w.things.pos[r].x = f64::from_bits(at.x.to_bits() + 1);
        tell(&format!("{name} monster's place, by one bit"), &w);
        w.things.pos[r] = at;
        change_tier(&mut w, r);
        tell(&format!("{name} monster's tier"), &w);
        change_tier(&mut w, r);
        tell(&format!("{name} monster's tier back"), &w);
        change_parked(&mut w, r);
        tell(&format!("{name} monster parked the other way"), &w);
        change_parked(&mut w, r);
        tell(&format!("{name} monster parked as it was"), &w);
    }
}

fn change_tier(w: &mut fio_world::World, r: usize) {
    w.things.tier[r] ^= 1;
}
fn change_parked(w: &mut fio_world::World, r: usize) {
    use fio_world::store::Parked;
    let to = if w.things.is_parked(r) {
        Parked::No
    } else {
        Parked::Thing
    };
    w.park_things([r], to);
}

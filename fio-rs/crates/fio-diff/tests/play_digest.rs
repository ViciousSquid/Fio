//! Every shipped map, played by a script, as digests of the whole state: two
//! versions of Fio play a map alike when they print the same (Rust only).
//!
//! `cargo test -p fio-diff --test play_digest -- --ignored --nocapture`
//!
//! To compare with an older version, copy this file into its `fio-diff/tests`
//! (without the lines marked "newer only"), run both, and compare the two
//! folders. By environment variables:
//!
//! * `PLAY_OUT`: the folder for a file of digests for each run; with none
//!   nothing is written, and each map is only played twice, at 1 and at 8
//!   workers, which must be alike;
//! * `PLAY_MAPS`: maps, or folders of them, `:` between (else `maps/`);
//! * `PLAY_TICKS`: how many ticks (3600), `PLAY_SCRIPTS` of `walk`, `rove` and
//!   `pair`, `PLAY_WORKERS` of numbers, `,` between;
//! * `PLAY_DUMP`: a tick at which the state itself is written, as text;
//! * `PLAY_DISK`: the far cells of a Big World are kept on the disk;
//! * `PLAY_MISS_TERRAIN`: monsters do not stand on terrain (they did not before
//!   December 2026), so that what else there is can be compared;
//! * `PLAY_TIME`: times only: the median, the mean, the 99th percentile and the
//!   worst of the ticks;
//! * `PLAY_SPANS`: with `PLAY_TIME`, that many of the worst ticks stage by
//!   stage, on the thread that ran them (a mean says nothing of a spike),
//!   and then what each stage took over the whole run.

use std::collections::HashMap;
use std::fmt::Write;
use std::path::{Path, PathBuf};

use fio_diff::workspace_root;
use fio_editor::editor::Editor;
use fio_entities::EntityContext;
use fio_format::sha256::Sha256; // older: fio_sim::sha256
use fio_json::{Map, Value};
use fio_logic::manager::{entity_type_for_io, EntityKind};
use fio_logic::registry::IoRegistry;
use fio_math::Vec3;
use fio_sim::publish::Frame;
use fio_sim::session::Held;
use fio_sim::PlaySession;
use fio_world::{ObjectRef, World};

const TICK: f64 = 1.0 / 60.0;
/// How long the roving player stays at each object.
const VISIT: u64 = 80;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Script {
    /// Walks, turns, jumps, uses and shoots, wherever that leads.
    Walk,
    /// Armed, goes from object to object: uses it, shoots at it, and sends it
    /// the inputs its kind takes.
    Rove,
    /// That, with a second player, who walks, and a save halfway that is
    /// loaded at once.
    Pair,
}

/// As the app opens it.
fn open(map: &Path) -> Editor {
    let registry = fio_editor::default_registry(Some(&root()));
    Editor::open_staged(map, registry, EntityContext::deterministic(), || {})
        .unwrap_or_else(|e| panic!("{}: {e:?}", map.display()))
}

fn root() -> PathBuf {
    workspace_root().join("..").canonicalize().unwrap()
}

/// `text` with each UUID that is not in the map file (made at random)
/// written as the order it was first seen in.
struct Ids {
    known: std::collections::HashSet<String>,
    new: HashMap<String, usize>,
}

impl Ids {
    fn of(map: &Path) -> Ids {
        // (From its file, else from a pack: the office map is in one.)
        let text = String::from_utf8(fio_format::pack_maps::read(map).unwrap()).unwrap();
        let mut known = std::collections::HashSet::new();
        Self::each(&text, |id| {
            known.insert(id.to_string());
        });
        Ids {
            known,
            new: HashMap::new(),
        }
    }

    fn at(b: &[u8]) -> bool {
        b.len() >= 36
            && b[..36].iter().enumerate().all(|(i, c)| match i {
                8 | 13 | 18 | 23 => *c == b'-',
                _ => c.is_ascii_hexdigit(),
            })
    }

    fn each(text: &str, mut f: impl FnMut(&str)) {
        let b = text.as_bytes();
        let mut dash = 0;
        // (A UUID's first dash is its ninth byte.)
        while let Some(d) = b[dash..].iter().position(|c| *c == b'-').map(|d| d + dash) {
            dash = d + 1;
            if d >= 8 && Self::at(&b[d - 8..]) {
                f(&text[d - 8..d + 28]);
                dash = d + 28;
            }
        }
    }

    fn plain(&mut self, text: String) -> String {
        let mut found = Vec::new();
        Self::each(&text, |id| {
            if !self.known.contains(id) {
                found.push(id.to_string());
            }
        });
        let mut out = text;
        for id in found {
            let n = self.new.len();
            let n = *self.new.entry(id.clone()).or_insert(n);
            if out.contains(&id) {
                out = out.replace(&id, &format!("new-{n}"));
            }
        }
        out
    }
}

fn short(text: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(text);
    h.hexdigest()[..12].to_string()
}

/// `text` without the seeds of flames: a thing made in Play has its from its
/// UUID, which is made at random.
fn unseeded(text: &str) -> String {
    let mut parts = text.split("\"effect_seed\":");
    let mut out = parts.next().unwrap_or("").to_string();
    for p in parts {
        out.push_str(p.trim_start_matches(|c: char| c.is_ascii_digit()));
    }
    out
}

/// The state in named parts, as text: what a save keeps, which is nearly all
/// of it, and what it leaves out.
fn state(s: &mut PlaySession, w: &World) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut save: Map = s.capture_save(w, "map", "now");
    if let Some(Value::Object(level)) = save.remove("level") {
        // (When a map that does not say was made is now.)
        for (k, v) in level.iter().filter(|(k, _)| k.as_str() != "created") {
            out.push((format!("level.{k}"), unseeded(&fio_json::dumps_compact(v))));
        }
    }
    if let Some(Value::Object(runtime)) = save.remove("runtime") {
        for (k, v) in runtime.iter() {
            out.push((format!("run.{k}"), fio_json::dumps_compact(v)));
        }
    }
    out.push(("rest".into(), fio_json::dumps_compact(&Value::Object(save))));
    let mut t = String::new();
    for p in s.players.iter() {
        let _ = writeln!(
            t,
            "{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}\n{:?}",
            p.body, p.vitals, p.arms, p.keys, p.hands, p.camera, p.dolly
        );
    }
    out.push(("players".into(), t));
    let mut t = String::new();
    let b = &s.props.soma;
    for i in 0..b.rows.len() {
        let r = &b.rows;
        let _ = writeln!(
            t,
            "{i} {:?} {:?} {:?} {:?} awake {} {} {}",
            r.position[i],
            r.orientation[i],
            r.velocity[i],
            r.spin[i],
            r.awake[i],
            b.support[i],
            b.held[i]
        );
    }
    out.push(("bodies".into(), t));
    let things = &w.things;
    let mut t = String::new();
    for r in 0..things.len() {
        let _ = writeln!(
            t,
            "{} {} {:?} {:?}",
            things.ids[r], things.names[r], things.pos[r], things.kind[r]
        );
    }
    out.push(("things".into(), t));
    let g = &s.gameplay.state;
    let mut t = format!("{:?} {:?}", g.level_change, g.level_complete_ui);
    let eye = s.render_eye();
    let _ = write!(
        t,
        "\n{eye:?}\n{:?}\n{:?}",
        s.cutscene.active(),
        s.monsters.combat.rng.clone().random()
    );
    out.push(("view".into(), t));
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn io_type(w: &World, o: ObjectRef) -> String {
    match o {
        ObjectRef::Brush(h) => w.brushes.record(h).map_or("unknown".into(), |r| {
            entity_type_for_io(
                Some(EntityKind::Brush),
                Some(r),
                fio_geometry::kinds::solid_tool_kind(r),
            )
        }),
        ObjectRef::Thing(h) => w.things.row(h).map_or("unknown".into(), |r| {
            entity_type_for_io(Some(EntityKind::Thing), Some(&w.things.props[r]), None)
        }),
    }
}

struct Stop {
    object: ObjectRef,
    id: String,
    inputs: Vec<String>,
    /// Where it was when Play began.
    first: Option<[f64; 3]>,
}

/// What the roving player goes to: some of each kind in turn, no kind left
/// out because another has thousands.
fn stops(w: &World) -> Vec<Stop> {
    let io = IoRegistry::with_shipped_plugins();
    let mut kinds: Vec<(String, Vec<Stop>)> = Vec::new();
    let brushes = (0..w.brushes.len()).map(|r| ObjectRef::Brush(w.brushes.handle(r)));
    for object in brushes.chain((0..w.things.len()).map(|r| ObjectRef::Thing(w.things.handle(r)))) {
        let (id, plain) = match object {
            ObjectRef::Brush(h) => {
                let rec = w.brushes.record(h).unwrap();
                (
                    rec.get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    rec.get("name").is_none(),
                )
            }
            ObjectRef::Thing(h) => (w.things.ids[w.things.row(h).unwrap()].to_string(), false),
        };
        let kind = io_type(w, object);
        if kind == "playerstart" || (plain && kind == "brush") {
            continue;
        }
        let stop = Stop {
            object,
            id,
            inputs: io.get_input_names(&kind),
            first: place(w, object),
        };
        match kinds.iter_mut().find(|k| k.0 == kind) {
            Some(k) => k.1.push(stop),
            None => kinds.push((kind, vec![stop])),
        }
    }
    let mut out = Vec::new();
    // (The later of a kind too: every so many of them.)
    let most = kinds.iter().map(|k| k.1.len()).max().unwrap_or(0).min(40);
    let mut kinds: Vec<_> = kinds
        .into_iter()
        .map(|(_, v)| {
            let step = v.len().div_ceil(40).max(1);
            v.into_iter().step_by(step).collect::<Vec<_>>().into_iter()
        })
        .collect();
    for _ in 0..most {
        out.extend(kinds.iter_mut().filter_map(Iterator::next));
    }
    out
}

/// Where an object is, or was made.
fn place(w: &World, o: ObjectRef) -> Option<[f64; 3]> {
    match o {
        ObjectRef::Thing(h) => w.things.row(h).map(|r| w.things.pos[r].to_array()),
        ObjectRef::Brush(h) => w.brushes.record(h)?.get("pos")?.as_vec3(),
    }
}

const WORDS: [&str; 13] = [
    "",
    "1",
    "50",
    "true",
    "255 128 0",
    "!player",
    "0.5",
    "ground",
    "distance:player",
    "sees:player",
    "nearest:monster",
    "fits:player",
    "a=3",
];

fn rove(s: &mut PlaySession, w: &mut World, stops: &[Stop], t: u64, on_disk: bool) -> Held {
    if t % 600 == 2 {
        // (Those the map has not set up are refused.)
        for what in fio_sim::items::ITEM_IDS
            .into_iter()
            .chain(["ammo", "armor"])
        {
            let _ = s.give_player(w, 0, what, 100);
        }
    }
    let (n, phase) = ((t / VISIT) as usize, t % VISIT);
    if t % 300 == 299 && s.players.dead() {
        s.respawn_player(w, 0, None);
    }
    if stops.is_empty() {
        return walk(s, t);
    }
    let round = n / stops.len();
    let stop = &stops[n % stops.len()];
    // What is on the disk is not in the world: it is sought where it was
    // when Play began, and is in the world again once the player is there.
    // (Without this a `PLAY_DISK` run stands still for every far stop, and
    // its times are those of a shorter journey.)
    let Some(at) = place(w, stop.object).or(stop.first.filter(|_| on_disk)) else {
        return Held::default();
    };
    if phase == 0 {
        // Beside it, on another side each time round.
        let side = [[70.0, 0.0], [0.0, 70.0], [-70.0, 0.0], [0.0, -70.0]][(n + round) % 4];
        let body = &mut s.players.body;
        body.pos = Vec3::new(
            (at[0] + side[0]) as f32,
            at[1] as f32 + 20.0,
            (at[2] + side[1]) as f32,
        );
        body.velocity = Vec3::ZERO;
        s.queue_weapon_slot((n % 5) as u8 + 1);
    }
    // Look at it.
    let eye = s.eye_now().pos;
    let d = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]];
    s.players.body.angle = fio_math::det::atan2(d[0], d[2]);
    s.players.body.pitch =
        fio_math::det::atan2(d[1], (d[0] * d[0] + d[2] * d[2]).sqrt()).clamp(-1.4, 1.4);
    if phase == 10 || phase == 45 {
        s.queue_use_key();
    }
    if phase % 12 == 6 && n % 4 != 0 {
        s.queue_shot();
    }
    if phase % 20 == 15 && !stop.inputs.is_empty() {
        let k = n * 4 + (phase / 20) as usize + round;
        let input = &stop.inputs[k % stop.inputs.len()];
        s.fire_input_to(w, &stop.id, &stop.id, input, WORDS[k % WORDS.len()]);
    }
    Held {
        forward: phase > 25 && phase < 50,
        left: phase > 60,
        jump: phase == 55,
        crouch: phase > 70,
        ..Default::default()
    }
}

fn pair(s: &mut PlaySession, w: &mut World, t: u64, load_at: u64) {
    if t == 5 {
        s.add_player(w);
    }
    let held = Held {
        forward: t % 300 < 200,
        right: t % 300 > 220,
        jump: t % 90 > 80,
        ..Default::default()
    };
    let mut input: fio_sim::input::PlayerInput = held.to_keys().into();
    input.look.0 = if t % 200 < 120 { 3.0 } else { -2.0 };
    input.actions.set(fio_sim::input::Action::Fire, t % 25 == 0);
    input.actions.set(fio_sim::input::Action::Use, t % 40 == 0);
    s.set_input(1, input);
    if t == load_at {
        s.whole_world(w);
        let saved = fio_json::dumps_compact(&Value::Object(s.capture_save(w, "map", "now")));
        let saved = fio_json::parse(&saved)
            .unwrap()
            .as_object()
            .unwrap()
            .clone();
        s.restore_save(
            w,
            fio_format::savegame::plan(saved, None, "map", true)
                .unwrap_or_else(|e| panic!("{e:?}")),
        );
    }
}

fn walk(s: &mut PlaySession, t: u64) -> Held {
    if t % 47 == 0 {
        s.queue_use_key();
    }
    if t % 29 == 3 {
        s.queue_shot();
    }
    if t % 600 == 100 {
        s.queue_weapon_slot((t / 600 % 5) as u8 + 1);
    }
    s.add_mouse(
        if t % 400 < 220 { 2.5 } else { -4.0 },
        if t % 100 < 50 { 0.5 } else { -0.5 },
    );
    Held {
        forward: t % 500 < 420,
        back: t % 500 > 460,
        left: t % 210 > 170,
        right: t % 350 > 310,
        jump: t % 130 > 122,
        crouch: t % 900 > 840,
        sprint: t % 260 > 200,
    }
}

/// Play `map`: what each part of the state came to, every 60 ticks.
fn play(map: &Path, script: Script, ticks: u64, dump: Option<(u64, &Path)>) -> String {
    let mut ids = Ids::of(map);
    let mut ed = open(map);
    let w = &mut ed.world;
    let Some(mut s) = PlaySession::start_prepared(w, &root(), &mut ed.grid_prep) else {
        return "no Player Start\n".into();
    };
    assert!(s.game.is_none(), "a map with no game code has a game"); // newer only
    s.grid.monsters_miss_terrain = std::env::var_os("PLAY_MISS_TERRAIN").is_some(); // newer only
    let mut on_disk = false;
    if std::env::var_os("PLAY_DISK").is_some() {
        let dir = std::env::temp_dir().join("fio-play-digest");
        let store = fio_sim::streaming::page_store::StoreOptions {
            dir,
            ..Default::default()
        };
        let on = s.stream_from_disk(
            w,
            &fio_sim::streaming::paging::PagingOptions { store, map: None },
        );
        println!("the far cells are on the disk: {on}");
        on_disk = on;
    }
    s.gameplay.state.outputs = Some(Vec::new());
    s.gameplay.state.log = Some(Vec::new());
    let stops = stops(w);
    let mut frame = Frame::default();
    let (mut heard, mut told, mut who, mut drawn) =
        (String::new(), String::new(), String::new(), Sha256::new());
    let (mut out, mut cost) = (String::new(), Vec::new());
    let timed = std::env::var_os("PLAY_TIME").is_some();
    let spans: usize = std::env::var("PLAY_SPANS").map_or(0, |v| v.parse().unwrap());
    fio_prof::set_enabled(timed && spans > 0);
    let mut worst: Vec<(f64, u64, Vec<fio_prof::Span>)> = Vec::new();
    let mut stages: std::collections::BTreeMap<&str, (f64, u32)> = Default::default();
    for t in 1..=ticks {
        let held = match script {
            Script::Walk => walk(&mut s, t),
            _ => rove(&mut s, w, &stops, t, on_disk),
        };
        if script == Script::Pair {
            pair(&mut s, w, t, ticks / 2 + 7);
        }
        let from = std::time::Instant::now();
        let ran = if script == Script::Walk && t % 2 == 0 {
            // As a frame of the app has it.
            s.advance(w, TICK * 1.000001, held)
        } else {
            let input = fio_sim::input::TickInput {
                keys: held.to_keys(),
                ..taken(&mut s)
            };
            s.step(w, &input);
            s.step_monster_ai(w);
            1
        };
        cost.push(from.elapsed().as_secs_f64() * 1e3);
        assert!(ran > 0);
        if timed {
            let took = *cost.last().unwrap();
            if spans > 0 {
                let mut threads = fio_prof::take();
                // The scripts drive the session from this thread.
                threads.retain(|t| t.spans.iter().any(|s| s.name == "tick"));
                let ran = threads.pop().map(|t| t.spans).unwrap_or_default();
                for s in &ran {
                    let all = stages.entry(s.name).or_default();
                    *all = (all.0 + (s.end_ns - s.start_ns) as f64 * 1e-6, all.1 + 1);
                }
                worst.push((took, t, ran));
                worst.sort_by(|a, b| b.0.total_cmp(&a.0));
                worst.truncate(spans);
            }
            continue;
        }
        PlaySession::publish(w, Some(&s), &mut frame);
        for name in fio_diff::numpy::names() {
            drawn.update(&fio_diff::numpy::column(&frame, name).unwrap());
        }
        for sound in s.take_sounds() {
            let _ = writeln!(heard, "{t} {sound:?}");
        }
        for line in s.take_notices() {
            let _ = writeln!(told, "{t} notice {line}");
        }
        let g = &mut s.gameplay.state;
        for c in std::mem::take(&mut g.console_commands) {
            let _ = writeln!(told, "{t} command {c}");
        }
        for (name, output, value) in g.outputs.iter_mut().flat_map(std::mem::take) {
            // (Who did a blow is told since December 2026: apart.)
            if ["OnDeath", "OnDamaged", "OnPlayerDeath"].contains(&output.as_str()) {
                let _ = writeln!(who, "{t} {name}.{output} {value:?}");
                let _ = writeln!(told, "{t} output {name}.{output}");
            } else {
                let _ = writeln!(told, "{t} output {name}.{output} {value:?}");
            }
        }
        for line in g.log.iter_mut().flat_map(std::mem::take) {
            let _ = writeln!(told, "{t} log {line:?}");
        }
        if let Some(change) = g.level_change.take() {
            let _ = writeln!(told, "{t} {change:?}");
        }
        if t % 90 == 0 && g.level_complete_ui.take().is_some() {
            let _ = writeln!(told, "{t} level complete");
        }
        if t % 60 == 0 || dump.is_some_and(|d| d.0 == t) {
            // (All of it in memory, to be read.)
            s.whole_world(w);
            let mut parts = state(&mut s, w);
            parts.push(("sounds".into(), heard.clone()));
            parts.push(("told".into(), told.clone()));
            parts.push(("who".into(), who.clone()));
            for (name, text) in parts {
                let text = ids.plain(text);
                if let Some((_, dir)) = dump.filter(|d| d.0 == t) {
                    std::fs::write(dir.join(format!("{name}.txt")), &text).unwrap();
                }
                if t % 60 == 0 {
                    let _ = writeln!(out, "{t} {name} {}", short(text.as_bytes()));
                }
            }
            if t % 60 == 0 {
                let _ = writeln!(out, "{t} drawn {}", &drawn.hexdigest()[..12]);
            }
        }
    }
    assert!(s.game.is_none()); // newer only
    s.stop(w);
    if timed {
        let mean = cost.iter().sum::<f64>() / cost.len() as f64;
        cost.sort_by(f64::total_cmp);
        let mut out = format!(
            "median {:.4} mean {mean:.4} p99 {:.4} worst {:.4} ms",
            cost[cost.len() / 2],
            cost[cost.len() * 99 / 100],
            cost[cost.len() - 1]
        );
        for (took, t, mut spans) in worst {
            let _ = write!(out, "\n  tick {t}: {took:.3} ms");
            spans.sort_by_key(|s| (s.start_ns, s.depth));
            for s in spans {
                let ms = (s.end_ns - s.start_ns) as f64 * 1e-6;
                if ms >= 0.2 {
                    let _ = write!(
                        out,
                        "\n  {}{} {ms:.3}",
                        "  ".repeat(s.depth as usize + 1),
                        s.name
                    );
                }
            }
        }
        let mut stages: Vec<_> = stages.into_iter().collect();
        stages.sort_by(|a, b| b.1 .0.total_cmp(&a.1 .0));
        for (name, (ms, times)) in stages {
            let _ = write!(out, "\n  all {name}: {ms:.2} ms in {times}");
        }
        return out;
    }
    let mut left = ed.level_data();
    left.as_object_mut().unwrap().remove("created");
    let _ = writeln!(
        out,
        "stopped {}",
        short(ids.plain(fio_json::dumps_compact(&left)).as_bytes())
    );
    out
}

/// What the script queued, for [`PlaySession::step`], which takes its own.
fn taken(s: &mut PlaySession) -> fio_sim::input::TickInput {
    use fio_sim::input::Action;
    let had = s.players.input.pending().clone();
    s.players.input.clear();
    fio_sim::input::TickInput {
        mouse: had.look,
        use_key: had.does(Action::Use),
        shoot: had.does(Action::Fire),
        weapon_slots: had.slots,
        ..Default::default()
    }
}

fn maps() -> Vec<PathBuf> {
    let given =
        std::env::var("PLAY_MAPS").unwrap_or_else(|_| root().join("maps").display().to_string());
    let mut out = Vec::new();
    for p in given.split(':').map(PathBuf::from) {
        if p.is_dir() {
            out.extend(fio_format::pack_maps::files(&p));
        } else {
            out.push(p);
        }
    }
    out.sort();
    out
}

fn listed(name: &str, or: &str) -> Vec<String> {
    std::env::var(name)
        .unwrap_or_else(|_| or.into())
        .split(',')
        .map(str::to_string)
        .collect()
}

#[test]
#[ignore = "minutes: every map played for a minute, six times"]
fn every_map_is_played_alike() {
    let ticks = std::env::var("PLAY_TICKS").map_or(3600, |t| t.parse().unwrap());
    let to = std::env::var("PLAY_OUT").ok().map(PathBuf::from);
    let dump: Option<u64> = std::env::var("PLAY_DUMP").ok().map(|t| t.parse().unwrap());
    let mut wrong = Vec::new();
    for map in maps() {
        let name = map.file_stem().unwrap().to_string_lossy().to_string();
        for script in listed("PLAY_SCRIPTS", "walk,rove,pair") {
            let how = match script.as_str() {
                "walk" => Script::Walk,
                "rove" => Script::Rove,
                _ => Script::Pair,
            };
            let mut first: Option<String> = None;
            for workers in listed("PLAY_WORKERS", "1,8") {
                let dir = to
                    .as_ref()
                    .map(|d| d.join(format!("{name}.{script}.{workers}")));
                if let (Some(dir), Some(_)) = (&dir, dump) {
                    std::fs::create_dir_all(dir).unwrap();
                }
                let dump = dump.zip(dir.as_deref());
                let (n, from) = (workers.parse().unwrap(), std::time::Instant::now());
                let got = fio_par::with_threads(n, || play(&map, how, ticks, dump));
                if std::env::var_os("PLAY_TIME").is_some() {
                    println!("{name} {script} {workers}: {got}");
                    continue;
                }
                println!(
                    "{name} {script} {workers}: {} in {:.1} s",
                    short(got.as_bytes()),
                    from.elapsed().as_secs_f64()
                );
                if let Some(dir) = &dir {
                    std::fs::write(
                        dir.with_file_name(format!("{name}.{script}.{workers}.txt")),
                        &got,
                    )
                    .unwrap();
                }
                if first.get_or_insert_with(|| got.clone()) != &got {
                    wrong.push(format!("{name} {script}: other at {workers} workers"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Each map as it is saved again, into `PLAY_OUT`.
#[test]
#[ignore = "writes the maps into PLAY_OUT"]
fn every_map_saved_again() {
    let Ok(to) = std::env::var("PLAY_OUT").map(PathBuf::from) else {
        return;
    };
    for map in maps() {
        let mut ed = open(&map);
        let file = to.join(map.file_name().unwrap());
        ed.save_as(&file)
            .unwrap_or_else(|e| panic!("{}: {e:?}", map.display()));
        let same = fio_format::pack_maps::read(&map).unwrap() == std::fs::read(&file).unwrap();
        println!(
            "{} {}",
            map.file_name().unwrap().to_string_lossy(),
            if same {
                "as it was"
            } else {
                "written otherwise"
            }
        );
    }
}

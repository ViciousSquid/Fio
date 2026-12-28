//! The example game `sdk/examples/deathmatch`, made into a package by the
//! exporter and played from it, commands and all, as the app plays it: that
//! what Fio offers a game is enough for one. Its `game/game.wasm` is
//! committed, so that this needs no WebAssembly target; the example's README
//! says how it is made from the source beside it.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::files_tests::one_package;
use crate::frame_rate_tests::play_to;
use crate::game_input::Press;
use crate::{headless_app, App};
use fio_editor::Editor;
use fio_format::package_session::PackageSession;
use fio_game::{Event, Game, Hit, Host};
use fio_world::ObjectRef;
use winit::keyboard::KeyCode;

const SECOND: usize = 60;

/// `sdk/examples/<name>`.
pub(crate) fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sdk/examples").join(name)
}

pub(crate) fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    // (What Cargo has built there is no part of it.)
    for e in std::fs::read_dir(from).unwrap().flatten().filter(|e| e.file_name() != "target") {
        let at = to.join(e.file_name());
        match e.path().is_dir() {
            true => copy(&e.path(), &at),
            false => drop(std::fs::copy(e.path(), at).unwrap()),
        }
    }
}

/// A Fio of nobody's in a folder of its own.
pub(crate) fn app(dir: &Path, map: Option<&Path>) -> App {
    let root = dir.join("Fio");
    for d in ["maps", "assets"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    let registry = fio_editor::default_registry(None);
    let ed = match map {
        Some(map) => Editor::open(map, registry, crate::new_context()),
        None => Editor::new_map(registry, crate::new_context()),
    };
    headless_app(ed.unwrap(), root)
}

/// The example, with these rules changed, exported from its project.
fn package(dir: &Path, rules: &[(&str, &str)]) -> PathBuf {
    package_of(dir, "deathmatch", "arena", rules)
}

/// That for any of them, from the map it is to begin in.
pub(crate) fn package_of(dir: &Path, name: &str, map: &str, rules: &[(&str, &str)]) -> PathBuf {
    package_with(dir, name, map, rules, |_| {})
}

/// ... with what `change` does to its folder first.
pub(crate) fn package_with(
    dir: &Path,
    name: &str,
    map: &str,
    rules: &[(&str, &str)],
    change: impl FnOnce(&Path),
) -> PathBuf {
    let project = dir.join(name);
    copy(&example(name), &project);
    change(&project);
    let file = project.join("game/data/match.txt");
    let mut text = std::fs::read_to_string(&file).unwrap();
    for (name, value) in rules {
        text += &format!("{name} {value}\n");
    }
    std::fs::write(&file, text).unwrap();
    let mut a = app(dir, Some(&project.join(format!("maps/{map}.json"))));
    let out = dir.join(format!("{name}.fiopak"));
    a.export_package(out.clone());
    let ctx = egui::Context::default();
    let since = Instant::now();
    while a.ui.export.exporting() {
        assert!(since.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(5));
        a.poll_export(&ctx);
    }
    assert!(out.is_file(), "{}", a.ui.status);
    out
}

pub(crate) fn folder(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fio-example-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// The package in Play.
pub(crate) fn play(dir: &Path, file: &Path) -> App {
    let mut a = app(dir, None);
    a.play_package(file);
    a.toggle_play();
    assert!(a.playing() && a.session.as_ref().unwrap().game.is_some(), "{}", a.ui.status);
    a.grabbed = true;
    feed(&mut a); // (which keys are the game's)
    a
}

/// Ticks as the app runs them at 60 frames a second: what the code asked of
/// the console is done before the next one.
pub(crate) fn run(a: &mut App, ticks: usize) {
    for _ in 0..ticks {
        a.run_map_commands();
        a.session.as_mut().unwrap().tick_on(&mut a.ed.world);
    }
}

pub(crate) fn command(a: &mut App, line: &str) {
    a.session.as_mut().unwrap().gameplay.state.console_commands.push(line.into());
    a.run_map_commands();
    a.poll_saves(true);
}

/// A key goes down, or up, and its effect is there to be seen.
pub(crate) fn key(a: &mut App, key: KeyCode, down: bool) {
    match down {
        true => drop(a.game_press(Press::Key(key), false)),
        false => a.game_release(Press::Key(key)),
    }
    feed(a);
    run(a, 2);
}

fn feed(a: &mut App) {
    let mut s = a.session.take().unwrap();
    a.feed_game_keys(&mut s, true);
    a.session = Some(s);
}

/// Seconds until the match is over, or the next one begins.
fn until(a: &mut App, over: bool, most: usize) {
    for _ in 0..most * SECOND {
        if clock(a).0 == over {
            return;
        }
        run(a, 1);
    }
    panic!("not in {most} seconds: {}", state(a));
}

/// What the game would keep in a save: the match as it is, as lines of text,
/// and what its helper is at after them.
pub(crate) fn state(a: &mut App) -> String {
    String::from_utf8_lossy(&a.session.as_mut().unwrap().game.as_mut().unwrap().save()).into_owned()
}

#[derive(Debug, PartialEq)]
struct Row {
    name: String,
    frags: i32,
    deaths: i32,
}

fn rows(a: &mut App) -> Vec<Row> {
    let state = state(a);
    let fighters = state.lines().filter_map(|l| l.strip_prefix("fighter\t"));
    let row = |l: &str| {
        let words: Vec<&str> = l.split('\t').collect();
        Row { name: words[9].trim_end().into(), frags: words[3].parse().unwrap(), deaths: words[4].parse().unwrap() }
    };
    fighters.map(row).collect()
}

/// Whether the match is over, and the seconds left of it or of the pause.
fn clock(a: &mut App) -> (bool, i32) {
    let state = state(a);
    let words: Vec<&str> = state.lines().next().unwrap().split('\t').collect();
    (words[1] == "1", words[2].parse::<i32>().unwrap() / SECOND as i32)
}

/// Every monster's place, health and orders, and the match, to the last bit.
pub(crate) fn everything(a: &mut App) -> String {
    let t = &a.ed.world.things;
    let mut all: Vec<String> = (0..t.len())
        .filter(|&r| matches!(&*t.kind[r], "monster" | "prop_physics"))
        .map(|r| {
            let p = |k| t.props[r].get(k).map(fio_json::dumps_compact);
            let now = ["health", "ammo", "dead", "walk_to", "angle", "inventory", "collect_collected"].map(p);
            format!("{} {:x?} {now:?}", t.ids[r], t.pos[r].to_array().map(f64::to_bits))
        })
        .collect();
    let p = &a.session.as_ref().unwrap().players;
    all.push(format!("{:?} {} {}", p.body.pos, p.vitals.health, p.vitals.dead));
    all.push(state(a));
    all.join("\n")
}

pub(crate) fn said(a: &App, text: &str) -> usize {
    a.ui.console.entries().iter().filter(|e| e.plain().contains(text)).count()
}

/// The words of an element of the GUI on the screen carried by `brush`;
/// `None` when it is not shown.
pub(crate) fn on_screen(a: &mut App, brush: &str, element: &str) -> Option<String> {
    let w = &a.ed.world;
    let named = |o: ObjectRef| matches!(o, ObjectRef::Brush(h) if w.brushes.record(h).is_some_and(|r| r.get("name").and_then(|n| n.as_str()) == Some(brush)));
    let guis = a.session.as_mut().unwrap().screen_guis(w, 0);
    let gui = guis.iter().find(|g| named(g.carrier))?;
    let elements = gui.layout.get("elements")?.as_array()?;
    let i = elements.iter().position(|e| e.get("name").and_then(|n| n.as_str()) == Some(element))?;
    gui.views[i].shown.then(|| gui.views[i].text.clone())
}

const ASH: &str = "52567769-6cbf-5018-af68-ae9e502dfeab";
const BIRCH: &str = "072cd8db-d3a9-5d31-bb80-b18cbb49c7ce";

fn row(a: &mut App, name: &str) -> (i32, i32) {
    rows(a).iter().find(|r| r.name == name).map(|r| (r.frags, r.deaths)).unwrap()
}

#[test]
fn it_is_played_from_its_package_to_both_its_limits() {
    let _one = one_package();
    let dir = folder("limits");
    let file = package(&dir, &[("frag_limit", "3"), ("time_limit", "100"), ("intermission", "2")]);
    let names = PackageSession::open(&file).unwrap().names;
    for name in ["maps/arena.json", "navigation/arena.json", "game/game.wasm", "game/data/match.txt"] {
        assert!(names.contains(name), "{names:?}");
    }
    assert!(!names.iter().any(|n| n.ends_with(".rs") || n.ends_with(".toml")), "{names:?}");

    let mut a = play(&dir, &file);
    run(&mut a, SECOND);
    assert_eq!(rows(&mut a).len(), 5);
    assert_eq!(on_screen(&mut a, "Clock", "clock").as_deref(), Some("1:39"));
    assert_eq!(on_screen(&mut a, "Board", "title"), None);

    // The bots fight it out by themselves, and take what they find.
    until(&mut a, true, 99);
    let best = rows(&mut a).into_iter().max_by_key(|r| r.frags).unwrap();
    assert_eq!(best.frags, 3);
    assert_eq!(on_screen(&mut a, "Board", "title"), Some(format!("First: {}, with 3", best.name)));
    assert!(on_screen(&mut a, "Feed", "feed").unwrap().contains(&format!("{} killed ", best.name)));
    let taken = |a: &App| said(a, ".OnPickup ") > 0;
    assert!(taken(&a), "nobody took anything");

    // The next begins by itself, with nothing of the last.
    until(&mut a, false, 3);
    run(&mut a, 2);
    assert!(rows(&mut a).iter().all(|r| (r.frags, r.deaths) == (0, 0)));
    assert_eq!(on_screen(&mut a, "Board", "title"), None);
    assert!(a.session.as_ref().unwrap().players.vitals.health == 100.0);

    // One that has no frag limit goes on until its time is up.
    let file = package(&dir, &[("frag_limit", "0"), ("time_limit", "20"), ("intermission", "2")]);
    let mut a = play(&dir, &file);
    run(&mut a, 19 * SECOND);
    assert!(!clock(&mut a).0);
    run(&mut a, SECOND + 1);
    assert!(clock(&mut a).0 && on_screen(&mut a, "Board", "title").is_some());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn hits_kills_and_keys_go_by_its_rules() {
    let _one = one_package();
    let dir = folder("rules");
    let file = package(&dir, &[("frag_limit", "2"), ("respawn", "1")]);
    let mut a = play(&dir, &file);
    run(&mut a, 2);
    let shot = format!("hurt {ASH} 1000 by {BIRCH}");
    let health = |a: &App| {
        let t = &a.ed.world.things;
        let r = (0..t.len()).find(|&r| &*t.ids[r] == ASH).unwrap();
        t.props[r].get("health").and_then(fio_json::Value::as_f64).unwrap()
    };
    // Whoever has just come is not hurt; two seconds later, he is.
    command(&mut a, &shot);
    run(&mut a, 1);
    assert_eq!((health(&a), row(&mut a, "Ash")), (100.0, (0, 0)));
    run(&mut a, 2 * SECOND);
    let (was, by) = (row(&mut a, "Ash").1, row(&mut a, "Birch").0);
    command(&mut a, &shot);
    run(&mut a, 1);
    assert_eq!((row(&mut a, "Ash").1, row(&mut a, "Birch").0), (was + 1, by + 1));
    assert!(on_screen(&mut a, "Feed", "feed").unwrap().ends_with("Birch killed Ash"));
    assert!(health(&a) <= 0.0);
    run(&mut a, SECOND + 2);
    assert_eq!(health(&a), 100.0);

    // The scores while Tab is down.
    assert_eq!(on_screen(&mut a, "Board", "title"), None);
    key(&mut a, KeyCode::Tab, true);
    assert_eq!(on_screen(&mut a, "Board", "title").as_deref(), Some("Scores"));
    key(&mut a, KeyCode::Tab, false);
    assert_eq!(on_screen(&mut a, "Board", "title"), None);

    // R begins again, there and then, without leaving Play.
    key(&mut a, KeyCode::KeyR, true);
    assert!(a.playing() && rows(&mut a).iter().all(|r| (r.frags, r.deaths) == (0, 0)));
    assert_eq!(clock(&mut a), (false, 299));
    // One's own fault is a frag less.
    run(&mut a, 2 * SECOND);
    let was = row(&mut a, "You").0;
    command(&mut a, "hurt !player 1000");
    run(&mut a, 3);
    assert_eq!(row(&mut a, "You").0, was - 1);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Whoever is dead is told what Escape does there: there is no editor about a
/// package that has the window to itself.
#[test]
fn the_death_screen_of_a_package_names_no_editor() {
    let _one = one_package();
    let dir = folder("death");
    let file = package(&dir, &[]);
    for alone in [false, true] {
        let mut a = play(&dir, &file);
        a.kiosk.on = alone;
        run(&mut a, 3 * SECOND);
        command(&mut a, "hurt !player 1000");
        a.play_frame(1.0 / 60.0 + 1e-10);
        a.play_frame(1.0 / 60.0);
        assert!(a.play_hud.state.dead);
        assert_eq!(a.play_hud.packaged, alone);
        assert_eq!(crate::hud::death_line(a.play_hud.packaged).contains("editor"), !alone);
        assert!(a.pause_key(KeyCode::Escape, false) && !a.playing(), "it leaves the game");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// A map with no death screen of Fio's has the pause menu on Escape, and
/// lives on after its own.
#[test]
fn a_map_without_the_death_screen_pauses_on_escape() {
    let _one = one_package();
    let dir = folder("own_death");
    let file = package(&dir, &[]);
    let mut a = play(&dir, &file);
    run(&mut a, 3 * SECOND);
    let w = &mut a.ed.world;
    for r in 0..w.things.len() {
        if &*w.things.kind[r] == "playerstart" {
            w.things.props[r].insert(fio_sim::hud::DEATH_SCREEN, fio_json::Value::Bool(false));
        }
    }
    command(&mut a, "hurt !player 1000");
    a.play_frame(1.0 / 60.0 + 1e-10);
    a.play_frame(1.0 / 60.0);
    assert!(a.play_hud.state.dead && a.play_hud.state.death.is_none());
    assert!(a.pause_key(KeyCode::Escape, false) && a.playing() && a.pause.is_some());
    a.close_pause();
    a.sim_home();
    command(&mut a, "respawn !player");
    a.play_frame(1.0 / 60.0 + 1e-10);
    a.play_frame(1.0 / 60.0);
    assert!(a.playing() && !a.play_hud.state.dead);
    std::fs::remove_dir_all(dir).unwrap();
}

/// The wiki's "Try again" (`Player-Start.md`): die, press Retry, live.
#[test]
fn the_wikis_try_again_screen_brings_the_player_back() {
    let dir = folder("try_again");
    std::fs::create_dir_all(dir.join("maps")).unwrap();
    let wire = |o: &str, t: &str, i: &str| format!(r#"{{"output":"{o}","target":"{t}","input":"{i}","parameter":"","delay":0.0,"fire_once":false}}"#);
    let map = format!(
        r#"{{"version":5,"brushes":[{{"id":"floor","pos":[0,-8,0],"size":[1024,16,1024],"type":"brush"}},
        {{"id":"again","name":"Again","hidden":true,"pos":[0,900,0],"size":[16,16,16],"textures":{{"north":"tools/gui.png"}},
          "io_connections":[{},{}],"gui_faces":{{"north":{{"size":[200,200],"enabled":false,"on_screen":true,"takes_pointer":true,
          "screen_size":0.5,"screen_anchor":"centre","elements":[{{"type":"button","name":"Retry","rect":[0,0,200,200],"text":"Retry"}}]}}}}}}],
        "things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"type":"playerstart","name":"Start","id":"start","primary":true,
          "death_screen":false}},"io_connections":[{}]}},
        {{"type":"logic_command","pos":[0,0,0],"properties":{{"type":"logic_command","name":"Revive","id":"r","command":"respawn !player"}}}}]}}"#,
        wire("OnRetry", "Again", "GuiOff"),
        wire("OnRetry", "Revive", "RunCommand"),
        wire("OnPlayerDeath", "Again", "GuiOn"),
    );
    let file = dir.join("maps/again.json");
    std::fs::write(&file, map).unwrap();
    let mut a = app(&dir, Some(&file));
    a.toggle_play();
    assert!(a.playing(), "{}", a.ui.status);
    let points = |a: &App| a.session.as_ref().unwrap().players[0].gui.pointer.is_some();
    for _ in 0..2 {
        run(&mut a, 10);
        command(&mut a, "hurt !player 1000");
        run(&mut a, 10);
        assert!(a.session.as_ref().unwrap().players[0].dead() && points(&a));
        assert!(a.session.as_mut().unwrap().click());
        run(&mut a, 10);
        assert!(!a.session.as_ref().unwrap().players[0].dead() && !points(&a));
    }
    // Its words, set while it plays.
    command(&mut a, "set Start death_screen true");
    command(&mut a, "set Start death_title OUT OF AIR");
    command(&mut a, "hurt !player 1000");
    run(&mut a, 10);
    let shown = a.session.as_ref().unwrap().death_screen(&a.ed.world).unwrap();
    assert_eq!(shown.title, "OUT OF AIR");
    a.toggle_play();
    std::fs::remove_dir_all(dir).unwrap();
}

/// A match gone back to goes as it went, whatever the number of threads.
#[test]
fn a_saved_match_goes_on_the_same_with_one_worker_and_eight() {
    let _one = one_package();
    let dir = folder("same");
    let file = package(&dir, &[]);
    let went = |workers: usize| {
        fio_par::with_threads(workers, || {
            let mut a = play(&dir, &file);
            run(&mut a, 25 * SECOND + 7);
            command(&mut a, "save mid");
            let mid = everything(&mut a);
            run(&mut a, 40 * SECOND);
            let on = everything(&mut a);
            assert!(rows(&mut a).iter().any(|r| r.frags > 0) && on != mid);
            command(&mut a, "load mid");
            assert_eq!(everything(&mut a), mid, "{workers} workers, as loaded");
            run(&mut a, 40 * SECOND);
            assert_eq!(everything(&mut a), on, "{workers} workers, after it");
            on
        })
    };
    assert_eq!(went(1), went(8));
    std::fs::remove_dir_all(dir).unwrap();
}

/// The match is the same at any frame rate, on any number of threads: what
/// the code asks of the console after a tick is done before the next one.
#[test]
fn a_match_is_the_same_however_many_ticks_a_frame_holds() {
    let _one = one_package();
    let dir = folder("frames");
    let file = package(&dir, &[]);
    let went = |workers: usize, frames: &[u32], taken: bool| {
        fio_par::with_threads(workers, || {
            let mut a = play(&dir, &file);
            a.grabbed = taken;
            let mut seen = Vec::new();
            for second in [10, 30, 60] {
                play_to(&mut a, frames, second * SECOND as u64);
                seen.push(everything(&mut a));
            }
            assert!(rows(&mut a).iter().map(|r| r.frags).sum::<i32>() > 5, "{:?}", rows(&mut a));
            seen
        })
    };
    let one = went(1, &[1], true);
    for (workers, frames, taken) in [(8, &[1][..], true), (1, &[2], true), (8, &[4], true), (1, &[8], true), (8, &[8], false), (8, &[0, 3, 0, 0, 1, 7], true), (1, &[4], false)] {
        for (at, (is, was)) in went(workers, frames, taken).iter().zip(&one).enumerate() {
            assert!(is == was, "{workers} workers, {frames:?} ticks a frame, the mouse taken: {taken}: another match at {at}");
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// The game's code, and how long each tick of it takes, its events and hits
/// with it.
struct Timed {
    game: Box<dyn Game>,
    now: Duration,
    /// A command it asks for after every tick besides; "": none.
    asks: &'static str,
    ticks: Arc<Mutex<Vec<Duration>>>,
}

impl Timed {
    fn time<R>(&mut self, f: impl FnOnce(&mut dyn Game) -> R) -> R {
        let since = Instant::now();
        let r = f(&mut *self.game);
        self.now += since.elapsed();
        r
    }
}

impl Game for Timed {
    fn start(&mut self, host: &mut dyn Host) {
        self.game.start(host);
    }
    fn tick(&mut self, host: &mut dyn Host, dt: f64) {
        self.time(|g| g.tick(host, dt));
        if !self.asks.is_empty() {
            assert!(host.command(self.asks));
        }
        self.ticks.lock().unwrap().push(std::mem::take(&mut self.now));
    }
    fn event(&mut self, host: &mut dyn Host, event: &Event) {
        self.time(|g| g.event(host, event));
    }
    fn before_hit(&mut self, hit: &Hit) -> f64 {
        self.time(|g| g.before_hit(hit))
    }
    fn minds_hits(&self) -> bool {
        self.game.minds_hits()
    }
    fn save(&mut self) -> Vec<u8> {
        self.game.save()
    }
    fn load(&mut self, host: &mut dyn Host, state: &[u8]) {
        self.game.load(host, state);
    }
    fn take_fault(&mut self) -> Option<String> {
        self.game.take_fault()
    }
    fn running(&self) -> bool {
        self.game.running()
    }
}

/// Prints how a long play goes and what the code takes: `FIO_LONG_SECONDS` of
/// it, by `FIO_LONG_RULES` ("mode teams,frag_limit 5").
#[test]
#[ignore = "a long play, to look at"]
fn a_long_play() {
    let _one = one_package();
    let dir = folder("long");
    let var = |name| std::env::var(name).unwrap_or_default();
    let (rules, seconds) = (var("FIO_LONG_RULES"), var("FIO_LONG_SECONDS").parse().unwrap_or(620));
    let rules: Vec<(&str, &str)> = rules.split(',').filter_map(|r| r.trim().split_once(' ')).collect();
    let file = package(&dir, &rules);
    let mut a = play(&dir, &file);
    let took = Arc::new(Mutex::new(Vec::new()));
    let s = a.session.as_mut().unwrap();
    s.game = s.game.take().map(|game| Box::new(Timed { game, now: Duration::ZERO, asks: "", ticks: took.clone() }) as _);
    let since = Instant::now();
    for second in 1..=seconds {
        run(&mut a, SECOND);
        assert!(a.session.as_ref().unwrap().game.as_ref().is_some_and(|g| g.running()), "{}", a.ui.status);
        if second % 20 == 0 {
            println!("{second} {:?} {:?}", clock(&mut a), rows(&mut a).iter().map(|r| (r.frags, r.deaths)).collect::<Vec<_>>());
        }
    }
    let whole = since.elapsed() / (seconds * SECOND) as u32;
    let mut took = std::mem::take(&mut *took.lock().unwrap());
    let mean = took.iter().sum::<Duration>() / took.len() as u32;
    took.sort_unstable();
    let at = |part: f64| took[((took.len() - 1) as f64 * part) as usize];
    println!("a tick {whole:?}; the code of it {mean:?}, half {:?}, 99 in 100 {:?}, at most {:?}", at(0.5), at(0.99), at(1.0));
    std::fs::remove_dir_all(dir).unwrap();
}

/// What a game that asks something of the console every tick costs at four
/// ticks a frame.
#[test]
#[ignore = "a measurement"]
fn what_a_command_every_tick_costs() {
    let _one = one_package();
    let dir = folder("asks");
    let file = package(&dir, &[]);
    for asks in ["", "setprop Clock said 1"] {
        for (ticks, taken) in [(1, true), (4, true), (4, false)] {
            let mut a = play(&dir, &file);
            a.grabbed = taken;
            let s = a.session.as_mut().unwrap();
            s.game = s.game.take().map(|game| Box::new(Timed { game, now: Duration::ZERO, asks, ticks: Default::default() }) as _);
            let mut took = Vec::new();
            for _ in 0..60 * SECOND / ticks {
                let since = Instant::now();
                a.play_frame(ticks as f64 / 60.0 + 1e-10);
                a.sim_home();
                took.push(since.elapsed());
            }
            took.sort_unstable();
            println!("'{asks}' every tick, {ticks} ticks a frame, the mouse taken {taken}: a frame {:?}, half {:?}, 99 in 100 {:?}", took.iter().sum::<Duration>() / took.len() as u32, took[took.len() / 2], took[took.len() * 99 / 100]);
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

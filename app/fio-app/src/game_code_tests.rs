//! A game's own code, from its file to Play, with a game made for the test
//! in the sandbox's place (`game_code_ui.rs`); and once with the sandbox.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::files_tests::one_package;
use crate::files_ui::FileFor;
use crate::ui::Pending;
use crate::{headless_app, App};
use fio_app::game_code::{Cache, Make};
use fio_editor::Editor;
use fio_game::testing::MockHost;
use fio_game::{Event, Files, Game, Hit, Host, CODE_PATH};
use fio_sim::io_host::LevelChange;

const START: &str = r#"{"brushes": [], "things": [{"type": "playerstart", "pos": [0, 40, 0], "properties": {"name": "start", "id": "s"}},
    {"type": "level_changer", "pos": [500, 40, 0], "properties": {"type": "level_changer", "name": "on", "id": "c", "target_map": "maps/next.json"}}]}"#;
const NEXT: &str = r#"{"brushes": [], "things": [{"type": "playerstart", "pos": [100, 40, 0], "properties": {"name": "front", "id": "s1"}}]}"#;

/// What the test's games did, in order: `made x`, `start`, `load 3`...
type Log = Arc<Mutex<Vec<String>>>;

struct Counter {
    log: Log,
    ticks: u8,
    fault: Option<String>,
    stopped: bool,
}

impl Game for Counter {
    fn start(&mut self, _: &mut dyn Host) {
        self.log.lock().unwrap().push("start".into());
    }
    fn tick(&mut self, _: &mut dyn Host, _: f64) {
        self.ticks += 1;
    }
    fn event(&mut self, _: &mut dyn Host, _: &Event) {}
    fn before_hit(&mut self, hit: &Hit) -> f64 {
        hit.damage
    }
    fn minds_hits(&self) -> bool {
        false
    }
    fn save(&mut self) -> Vec<u8> {
        vec![self.ticks]
    }
    fn load(&mut self, _: &mut dyn Host, state: &[u8]) {
        self.ticks = state[0];
        self.log.lock().unwrap().push(format!("load {}", state[0]));
    }
    fn take_fault(&mut self) -> Option<String> {
        self.stopped |= self.fault.is_some();
        self.fault.take()
    }
    fn running(&self) -> bool {
        !self.stopped && self.fault.is_none()
    }
}

fn module(name: &str) -> Vec<u8> {
    [b"\0asm\x01\0\0\0", name.as_bytes()].concat()
}

/// A project of two maps, its code and the app on the first; what is
/// compiled is told in the log by its last letters.
fn app(tag: &str, code: Option<&str>) -> (App, PathBuf, Log) {
    let dir = std::env::temp_dir().join(format!("fio-game-code-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for d in ["maps", "assets", "game"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    std::fs::write(dir.join("maps/start.json"), START).unwrap();
    std::fs::write(dir.join("maps/next.json"), NEXT).unwrap();
    if let Some(name) = code {
        std::fs::write(dir.join(CODE_PATH), module(name)).unwrap();
    }
    let (a, log) = on(&dir);
    (a, dir, log)
}

fn on(dir: &Path) -> (App, Log) {
    let ed = Editor::open(dir.join("maps/start.json"), fio_editor::default_registry(None), crate::new_context()).unwrap();
    let mut a = headless_app(ed, dir.to_path_buf());
    let log = Log::default();
    a.game_code.cache = cache(&log);
    (a, log)
}

fn cache(log: &Log) -> Cache {
    let log = log.clone();
    Cache::with(move |bytes| {
        let name = String::from_utf8_lossy(&bytes[8..]).into_owned();
        log.lock().unwrap().push(format!("compiled {name}"));
        if name == "bad" {
            return Err("it is no good".into());
        }
        let log = log.clone();
        Ok(Box::new(move |files: Arc<dyn Files>| {
            if !files.names().is_empty() {
                log.lock().unwrap().push(format!("reads {}", files.names().join(" ")));
            }
            let game = Counter { log: log.clone(), ticks: 0, fault: None, stopped: false };
            Ok(Box::new(game) as Box<dyn Game>)
        }) as Make)
    })
}

fn lines(log: &Log) -> Vec<String> {
    std::mem::take(&mut log.lock().unwrap())
}

fn to(a: &mut App, map: &str) {
    a.follow_level_change(LevelChange {
        target_map: Some(format!("maps/{map}.json")),
        destination_spawn: String::new(),
        generate: false,
        generator_params: None,
    });
}

fn has_game(a: &App) -> bool {
    a.session.as_ref().is_some_and(|s| s.game.is_some())
}

fn console_says(a: &App, text: &str) -> usize {
    a.ui.console.entries().iter().filter(|e| e.plain().contains(text)).count()
}

fn start_game(a: &mut App) {
    a.session.as_mut().unwrap().game.as_mut().unwrap().start(&mut MockHost::default());
}

fn tick(a: &mut App) {
    a.session.as_mut().unwrap().game.as_mut().unwrap().tick(&mut MockHost::default(), 0.0);
}

fn ticks(a: &mut App) -> Vec<u8> {
    a.session.as_mut().unwrap().game.as_mut().unwrap().save()
}

fn export(a: &mut App, file: &Path) {
    a.export_package(file.into());
    let ctx = egui::Context::default();
    let since = Instant::now();
    while a.ui.export.exporting() {
        assert!(since.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(5));
        a.poll_export(&ctx);
    }
}

#[test]
fn play_gets_the_projects_code_compiled_once() {
    let (mut a, dir, log) = app("once", Some("one"));
    assert_eq!(lines(&log), Vec::<String>::new(), "nothing of it is touched outside Play");
    for _ in 0..3 {
        a.toggle_play();
        assert!(has_game(&a) && ticks(&mut a) == [0]);
        tick(&mut a);
        a.toggle_play();
    }
    assert_eq!(lines(&log), ["compiled one"]);
    // Built again, it is read again.
    std::fs::write(dir.join(CODE_PATH), module("other")).unwrap();
    a.toggle_play();
    assert!(has_game(&a));
    assert_eq!(lines(&log), ["compiled other"]);
    a.toggle_play();
    // Taken away, there is none.
    std::fs::remove_file(dir.join(CODE_PATH)).unwrap();
    a.toggle_play();
    assert!(a.playing() && !has_game(&a));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn what_the_game_keeps_goes_to_the_next_world() {
    let (mut a, dir, log) = app("carry", Some("one"));
    a.toggle_play();
    start_game(&mut a);
    (0..3).for_each(|_| tick(&mut a));
    to(&mut a, "next");
    assert!(a.ed.path.as_ref().unwrap().ends_with("maps/next.json") && has_game(&a));
    // Before it has started there, what it keeps is not lost.
    assert_eq!(ticks(&mut a), [3]);
    start_game(&mut a);
    tick(&mut a);
    assert_eq!(ticks(&mut a), [4]);
    assert_eq!(lines(&log), ["compiled one", "start", "start", "load 3"]);
    // Into a made world, which has no file, and out of it.
    a.follow_level_change(LevelChange { target_map: None, destination_spawn: String::new(), generate: true, generator_params: None });
    assert!(a.ed.path.is_none() && has_game(&a), "{}", a.ui.status);
    start_game(&mut a);
    assert_eq!(ticks(&mut a), [4]);
    to(&mut a, "start");
    start_game(&mut a);
    assert_eq!(ticks(&mut a), [4]);
    // A new Play is a new game.
    a.toggle_play();
    a.toggle_play();
    start_game(&mut a);
    assert_eq!(ticks(&mut a), [0]);
    assert!(!lines(&log).iter().any(|l| l.starts_with("compiled")));
    a.toggle_play();
    // An untitled world of one's own is no game's.
    a.proceed(Pending::New);
    assert!(a.game_home().is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn what_it_reads_is_listed_for_each_play() {
    let _one = one_package();
    let (mut a, dir, log) = app("reads", Some("one"));
    std::fs::create_dir_all(dir.join("game/data")).unwrap();
    std::fs::write(dir.join("game/data/a"), "1").unwrap();
    a.toggle_play();
    // In its next world the same game, so the same files; not the next time.
    std::fs::write(dir.join("game/data/b"), "2").unwrap();
    to(&mut a, "next");
    assert!(has_game(&a));
    a.toggle_play();
    a.toggle_play();
    assert_eq!(lines(&log), ["compiled one", "reads a", "reads a", "reads a b"]);
    a.toggle_play();
    let line = a.export_code_line().unwrap();
    assert!(line.contains("2 file(s)"), "{line}");
    let file = dir.join("game.fiopak");
    export(&mut a, &file);
    let (mut b, away, log) = app("reads-away", Some("mine"));
    std::fs::create_dir_all(away.join("game/data")).unwrap();
    std::fs::write(away.join("game/data/mine"), "").unwrap();
    b.play_package(&file);
    b.toggle_play();
    to(&mut b, "next");
    assert_eq!(lines(&log), ["compiled one", "reads a b", "reads a b"]);
    // Too much: told, and not run.
    std::fs::File::create(dir.join("game/data/big")).unwrap().set_len(17 << 20).unwrap();
    a.toggle_play();
    assert!(a.playing() && !has_game(&a) && a.ui.status.contains("too large"), "{}", a.ui.status);
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(away).unwrap();
}

/// Of the test's games, how many are here, compiled or playing: each has a
/// hold of the log, as have the test and the app.
fn live(log: &Log) -> usize {
    Arc::strong_count(log) - 2
}

#[test]
fn a_world_without_code_makes_nothing() {
    let _one = one_package();
    let (mut a, dir, log) = app("idle", None);
    let bare = dir.join("bare.fiopak");
    export(&mut a, &bare);
    a.export_code_line();
    a.console_submit("spawn light");
    a.toggle_play();
    to(&mut a, "next");
    assert!(a.playing() && !has_game(&a) && !a.wait_for_code());
    a.toggle_play();
    a.play_package(&bare);
    a.toggle_play();
    a.toggle_play();
    assert!(a.package.is_some() && lines(&log).is_empty() && live(&log) == 0);
    assert!(a.game_code.data.is_none() && a.game_code.carry.is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn code_is_compiled_to_play_and_let_go_after() {
    let _one = one_package();
    let (mut a, dir, log) = app("let-go", Some("one"));
    let (none, elsewhere, _) = app("let-go-none", None);
    drop(none);
    let file = dir.join("game.fiopak");
    // Opened, edited, looked at: nothing yet.
    a.console_submit("spawn light");
    a.export_code_line();
    a.file_chosen(dir.join("maps/next.json"), 0, FileFor::OpenMap);
    assert!(lines(&log).is_empty() && live(&log) == 0);
    a.toggle_play();
    assert_eq!(live(&log), 2, "the code, and the game");
    a.toggle_play();
    assert_eq!(live(&log), 1, "the game is gone; the code is there to play again");
    assert!(a.game_code.data.is_none());
    // Another world of the same game keeps it, one of no game does not.
    a.file_chosen(dir.join("maps/start.json"), 0, FileFor::OpenMap);
    assert_eq!(live(&log), 1);
    a.file_chosen(elsewhere.join("maps/start.json"), 0, FileFor::OpenMap);
    assert_eq!(live(&log), 0);
    // To be exported it is compiled, and let go in the same way.
    a.file_chosen(dir.join("maps/start.json"), 0, FileFor::OpenMap);
    export(&mut a, &file);
    assert!(file.is_file() && live(&log) == 1, "{}", a.ui.status);
    a.proceed(Pending::New);
    assert_eq!(live(&log), 0);
    // A package opened in the editor is only read. (Else it is played at
    // once, and compiled for that.)
    lines(&log);
    a.ui.settings.path = dir.join("test-settings.ini");
    std::fs::write(&a.ui.settings.path, "[Kiosk]\nlaunch_in_editor = True\n").unwrap();
    a.play_package(&file);
    assert!(a.package.is_some() && lines(&log).is_empty() && live(&log) == 0);
    a.toggle_play();
    to(&mut a, "next");
    assert_eq!(live(&log), 2);
    a.proceed(Pending::New);
    assert!(a.package.is_none() && live(&log) == 0);
    // Turned off, never; what was there goes.
    a.file_chosen(dir.join("maps/start.json"), 0, FileFor::OpenMap);
    a.toggle_play();
    a.toggle_play();
    lines(&log);
    a.ui.settings.prefs = fio_app::prefs::Prefs::load("[Settings]\nrun_game_code = False\n");
    a.toggle_play();
    a.toggle_play();
    export(&mut a, &file);
    std::fs::remove_file(&a.ui.settings.path).unwrap();
    a.play_package(&file);
    a.toggle_play();
    assert!(a.playing() && !has_game(&a) && lines(&log).is_empty() && live(&log) == 0);
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(elsewhere).unwrap();
}

/// So what those two tests count is every sandbox there is.
#[test]
fn a_sandbox_is_made_in_one_place() {
    let top = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let crates = ["engine", "editor", "app", "tests"].into_iter().flat_map(|group| std::fs::read_dir(top.join(group)).unwrap().flatten());
    let mut made = Vec::new();
    for krate in crates.filter(|c| c.file_name() != "fio-game") {
        let mut folders = vec![krate.path().join("src")];
        while let Some(folder) = folders.pop() {
            for e in std::fs::read_dir(folder).into_iter().flatten().flatten() {
                if e.path().is_dir() {
                    folders.push(e.path());
                } else if e.file_name().to_string_lossy().ends_with("tests.rs") {
                    continue;
                } else if std::fs::read_to_string(e.path()).is_ok_and(|text| text.contains(concat!("Sandbox", "::new("))) {
                    made.push(e.file_name());
                }
            }
        }
    }
    assert_eq!(made, ["game_code.rs"]);
}

#[test]
fn a_project_from_elsewhere_is_told_of_once() {
    let (mut a, dir, _) = app("stranger-root", None);
    let (_, theirs, _) = app("stranger", Some("theirs"));
    a.file_chosen(theirs.join("maps/start.json"), 0, FileFor::OpenMap);
    a.toggle_play();
    assert!(has_game(&a));
    assert_eq!(a.ui.status, fio_app::game_code::SAYS);
    a.toggle_play();
    a.ui.status.clear();
    a.toggle_play();
    assert!(has_game(&a) && a.ui.status != fio_app::game_code::SAYS);
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(theirs).unwrap();
}

#[test]
fn a_game_that_stopped_carries_nothing_and_says_why_once() {
    let (mut a, dir, log) = app("fault", Some("one"));
    a.toggle_play();
    let faulty = Counter { log: log.clone(), ticks: 9, fault: Some("it ran too long".into()), stopped: false };
    a.session.as_mut().unwrap().game = Some(Box::new(faulty));
    assert!(a.game_leaves().is_none());
    a.tell_game_fault();
    a.tell_game_fault();
    assert!(a.playing(), "the world goes on");
    assert!(a.ui.status.contains("it ran too long"), "{}", a.ui.status);
    a.toggle_play();
    // Why was taken by another, who put it in the console: a toast says so.
    a.toggle_play();
    a.session.as_mut().unwrap().game = Some(Box::new(Counter { log, ticks: 0, fault: None, stopped: true }));
    a.tell_game_fault();
    assert!(a.ui.status.contains("the console says why"), "{}", a.ui.status);
    a.ui.status.clear();
    a.tell_game_fault();
    assert!(a.ui.status.is_empty(), "once");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_setting_turns_it_off() {
    let (mut a, dir, log) = app("off", Some("one"));
    a.ui.settings.prefs = fio_app::prefs::Prefs::load("[Settings]\nrun_game_code = False\n");
    a.toggle_play();
    assert!(a.playing() && !has_game(&a) && lines(&log).is_empty());
    assert_eq!(console_says(&a, "was not run"), 1);
    a.toggle_play();
    a.ui.settings.prefs = fio_app::prefs::Prefs::load("");
    a.toggle_play();
    assert!(has_game(&a));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn code_that_will_not_do_leaves_the_world_playing() {
    let (mut a, dir, log) = app("bad", Some("bad"));
    for _ in 0..2 {
        a.toggle_play();
        assert!(a.playing() && !has_game(&a));
        a.toggle_play();
    }
    assert_eq!(lines(&log), ["compiled bad"], "not tried again");
    assert!(console_says(&a, "it is no good") >= 1);
    std::fs::write(dir.join(CODE_PATH), "#!/bin/sh").unwrap();
    a.toggle_play();
    assert!(a.playing() && !has_game(&a) && lines(&log).is_empty());
    assert!(console_says(&a, "not a WebAssembly module") >= 1);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Counts its ticks, and keeps the number; `api`, and what else it does in one.
fn counts(api: i32, more: &str) -> Vec<u8> {
    let text = format!(
        r#"(module (memory (export "memory") 1)
        (func (export "fio_api") (result i32) (i32.const {api}))
        (func (export "fio_alloc") (param i32) (result i32) (i32.const 1024))
        (func (export "fio_tick") (param f64) (i32.store8 (i32.const 0) (i32.add (i32.load8_u (i32.const 0)) (i32.const 1))) {more})
        (func (export "fio_save") (result i64) (i64.const 1))
        (func (export "fio_load") (param i32 i32) (i32.store8 (i32.const 0) (i32.load8_u (local.get 0)))))"#
    );
    wat::parse_str(text).unwrap()
}

#[test]
fn the_sandbox_runs_it() {
    let _one = one_package();
    let (mut a, dir, _) = app("sandbox", None);
    a.game_code.cache = Cache::default();
    let (code, file) = (dir.join(CODE_PATH), dir.join("game.fiopak"));
    // For another Fio: neither packed nor run.
    std::fs::write(&code, counts(99, "")).unwrap();
    export(&mut a, &file);
    assert!(!file.exists() && a.ui.status.contains("would not run"), "{}", a.ui.status);
    a.toggle_play();
    assert!(a.playing() && !has_game(&a));
    a.toggle_play();

    std::fs::write(&code, counts(1, "")).unwrap();
    export(&mut a, &file);
    assert!(file.is_file(), "{}", a.ui.status);
    let (mut b, away, _) = app("sandbox-away", None);
    b.game_code.cache = Cache::default();
    b.play_package(&file);
    b.toggle_play();
    start_game(&mut b);
    (0..3).for_each(|_| tick(&mut b));
    to(&mut b, "next");
    assert!(has_game(&b), "{}", b.ui.status);
    start_game(&mut b);
    tick(&mut b);
    assert_eq!(ticks(&mut b), [4]);
    b.toggle_play();
    b.toggle_play();
    start_game(&mut b);
    assert_eq!(ticks(&mut b), [0], "a new game");

    // One that will not end is stopped, and the world goes on.
    std::fs::write(&code, counts(1, "(loop (br 0))")).unwrap();
    a.toggle_play();
    start_game(&mut a);
    tick(&mut a);
    a.tell_game_fault();
    assert!(a.playing() && a.game_leaves().is_none());
    assert!(a.ui.status.starts_with("The game's own code stopped: "), "{}", a.ui.status);
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(away).unwrap();
}

#[test]
fn code_that_would_not_run_is_not_packed() {
    let (mut a, dir, log) = app("unfit", Some("bad"));
    let file = dir.join("game.fiopak");
    export(&mut a, &file);
    assert!(!file.exists() && a.ui.status.contains("it is no good"), "{}", a.ui.status);
    std::fs::write(dir.join(CODE_PATH), module("good")).unwrap();
    export(&mut a, &file);
    assert!(file.is_file(), "{}", a.ui.status);
    // Compiled for that, it is not again for Play.
    a.toggle_play();
    assert!(has_game(&a));
    assert_eq!(lines(&log), ["compiled bad", "compiled good"]);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_package_plays_its_own_code_and_no_other() {
    let _one = one_package();
    let (mut a, dir, _) = app("package", Some("theirs"));
    // Changed since it was saved: what is packed is a copy, and the code is
    // still the project's.
    a.console_submit("spawn light");
    let file = dir.join("game.fiopak");
    assert!(a.export_code_line().unwrap().contains(CODE_PATH));
    export(&mut a, &file);
    assert!(file.is_file(), "{}", a.ui.status);
    std::fs::remove_file(dir.join(CODE_PATH)).unwrap();
    assert!(a.export_code_line().is_none());
    let bare = dir.join("bare.fiopak");
    export(&mut a, &bare);

    // Played in a Fio whose own project has code as well, and code lying
    // about in other places.
    let (_, away, _) = app("away", Some("mine"));
    for at in ["assets/game/game.wasm", "maps/game/game.wasm", "game.wasm"] {
        std::fs::create_dir_all(away.join(at).parent().unwrap()).unwrap();
        std::fs::write(away.join(at), module("stray")).unwrap();
    }
    let (mut b, log) = on(&away);
    b.play_package(&file);
    // (With no window it opens in the editor: there it is told.)
    assert_eq!(b.ui.status, fio_app::game_code::SAYS);
    b.toggle_play();
    assert!(has_game(&b));
    assert_eq!(lines(&log), ["compiled theirs"]);
    start_game(&mut b);
    tick(&mut b);
    // On to its next world, the same game.
    to(&mut b, "next");
    assert!(b.package.is_some() && has_game(&b), "{}", b.ui.status);
    start_game(&mut b);
    assert_eq!(ticks(&mut b), [1]);
    assert_eq!(lines(&log), ["start", "start", "load 1"]);
    // A package without code plays without.
    b.toggle_play();
    b.play_package(&bare);
    assert!(b.ui.status.starts_with("Loaded package"), "{}", b.ui.status);
    b.toggle_play();
    assert!(b.playing() && !has_game(&b) && lines(&log).is_empty(), "not the project's");
    b.toggle_play();
    // Then a map of one's own: its own project's.
    b.file_chosen(away.join("maps/next.json"), 0, FileFor::OpenMap);
    b.toggle_play();
    assert_eq!(lines(&log), ["compiled mine"]);
    // One by itself has none, whatever Fio's project has.
    std::fs::create_dir_all(dir.join("loose/game")).unwrap();
    std::fs::write(dir.join("loose/alone.json"), NEXT).unwrap();
    std::fs::write(dir.join("loose").join(CODE_PATH), module("loose")).unwrap();
    b.file_chosen(dir.join("loose/alone.json"), 0, FileFor::OpenMap);
    b.toggle_play();
    assert!(b.playing() && !has_game(&b) && lines(&log).is_empty());
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(away).unwrap();
}


/// A save made in another world of the game: the game there is given what it
/// had when it was saved, not what it had as it left, and is not started.
#[test]
fn a_save_of_another_world_gives_the_code_what_it_had() {
    let (mut a, dir, log) = app("across", Some("x"));
    a.toggle_play();
    let command = |a: &mut App, line: &str| {
        a.session.as_mut().unwrap().gameplay.state.console_commands.push(line.into());
        a.run_map_commands();
        a.poll_saves(true);
    };
    let ticks = |a: &mut App, n| {
        for _ in 0..n {
            a.session.as_mut().unwrap().tick_on(&mut a.ed.world);
        }
    };
    ticks(&mut a, 3);
    command(&mut a, "save trip");
    ticks(&mut a, 2);
    a.follow_level_change(LevelChange { target_map: Some("maps/next.json".into()), destination_spawn: String::new(), generate: false, generator_params: None });
    ticks(&mut a, 1);
    assert_eq!(lines(&log), ["compiled x", "start", "start", "load 5"]);
    command(&mut a, "load trip");
    assert!(a.playing() && a.ed.path.as_ref().unwrap().ends_with("start.json"), "{}", a.ui.status);
    ticks(&mut a, 1);
    assert_eq!(lines(&log), ["load 3"]);
    assert_eq!(a.session.as_mut().unwrap().game.as_mut().unwrap().save(), [4]);
    std::fs::remove_dir_all(dir).unwrap();
}

/// The sandbox, the simulation and the files together: the code reads the
/// same data in its project and in its package, and says it in the console.
#[test]
fn the_code_reads_its_data_in_project_and_package() {
    let _one = one_package();
    let (mut a, dir, _) = app("read-data", None);
    a.game_code.cache = Cache::default();
    let text = r#"(module
        (import "fio" "data_read" (func $read (param i32 i32 i32 i32 i32) (result i32)))
        (import "fio" "log" (func $log (param i32 i32) (result i32)))
        (memory (export "memory") 1)
        (data (i32.const 0) "said/hello.txt")
        (func (export "fio_api") (result i32) (i32.const 1))
        (func (export "fio_start") (drop (call $log (i32.const 100) (call $read (i32.const 0) (i32.const 14) (i32.const 0) (i32.const 100) (i32.const 50))))))"#;
    std::fs::write(dir.join(CODE_PATH), wat::parse_str(text).unwrap()).unwrap();
    std::fs::create_dir_all(dir.join("game/data/said")).unwrap();
    std::fs::write(dir.join("game/data/said/hello.txt"), "good day").unwrap();
    let play = |a: &mut App| {
        a.toggle_play();
        a.session.as_mut().unwrap().tick_on(&mut a.ed.world);
        a.run_map_commands();
        a.toggle_play();
        console_says(a, "good day")
    };
    assert_eq!(play(&mut a), 1);
    let file = dir.join("game.fiopak");
    export(&mut a, &file);
    let (mut b, away, _) = app("read-data-away", None);
    b.game_code.cache = Cache::default();
    b.play_package(&file);
    assert_eq!(play(&mut b), 1, "{}", b.ui.status);
    std::fs::remove_dir_all(dir).unwrap();
    std::fs::remove_dir_all(away).unwrap();
}

/// What is not saved is in the autosave file before the code runs, whatever
/// the periodic autosave is set to.
#[test]
fn unsaved_work_is_kept_before_the_code_runs() {
    let kept = |a: &mut App| -> Option<String> {
        let file = a.autosave.path(&a.root, a.ed.path.as_deref());
        let held = std::fs::read_to_string(&file).ok();
        let said = a.ui.console.entries().iter().any(|e| e.plain().contains(&file.file_name().unwrap().to_string_lossy().into_owned()));
        assert_eq!(said, held.is_some());
        held
    };
    let (mut a, dir, _) = app("kept", Some("x"));
    let map = std::fs::read(dir.join("maps/start.json")).unwrap();
    // Nothing is unsaved.
    a.toggle_play();
    assert!(has_game(&a) && kept(&mut a).is_none());
    a.toggle_play();
    a.console_submit("spawn light");
    assert!(a.ed.is_modified());
    // Its code is not to run.
    a.ui.settings.prefs.run_game_code = false;
    a.toggle_play();
    assert!(kept(&mut a).is_none());
    a.toggle_play();
    a.ui.settings.prefs.run_game_code = true;
    a.toggle_play();
    assert!(has_game(&a) && kept(&mut a).unwrap().contains("light"));
    a.toggle_play();
    assert!(a.ed.is_modified(), "it is still not saved");
    assert_eq!(std::fs::read(dir.join("maps/start.json")).unwrap(), map);
    std::fs::remove_dir_all(&dir).unwrap();
    // A map without code does not wait.
    let (mut a, dir, _) = app("kept-none", None);
    a.console_submit("spawn light");
    a.toggle_play();
    assert!(a.playing() && kept(&mut a).is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

//! Games whose helpers do all they can to stay: endless, greedy, failing,
//! stopped or loaded over in the middle of a job; and one that asks without end.

use fio_format::savegame as doc;
use fio_game::Sandbox;
use fio_json::Value;
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::World;
use std::sync::Mutex;
use std::time::Instant;

/// One at a time: they count the threads of the program.
static ALONE: Mutex<()> = Mutex::new(());

/// A game of 8 helpers that gives each a job a tick and adds up what they
/// answer; `help` is what one does with a job.
fn game(help: &str) -> Vec<u8> {
    wat::parse_str(format!(
        r#"(module
        (import "fio" "helpers" (func $helpers (param i32) (result i32)))
        (import "fio" "give" (func $give (param i32 i32 i32) (result i32)))
        (memory (export "memory") 1)
        (global $n (mut i32) (i32.const 1))
        (func (export "fio_api") (result i32) (i32.const 1))
        (func (export "fio_alloc") (param i32) (result i32) (i32.const 1024))
        (func (export "fio_start") (drop (call $helpers (i32.const 8))))
        (func (export "fio_tick") (param f64) (local $h i32)
            (global.set $n (i32.add (global.get $n) (i32.const 1)))
            (loop $l (i32.store (i32.const 0) (i32.add (global.get $n) (local.get $h)))
                (drop (call $give (local.get $h) (i32.const 0) (i32.const 4)))
                (br_if $l (i32.lt_u (local.tee $h (i32.add (local.get $h) (i32.const 1))) (i32.const 8)))))
        (func (export "fio_helped") (param $h i32) (param $p i32) (param $len i32)
            (global.set $n (i32.add (i32.mul (global.get $n) (i32.const 31)) (i32.load (local.get $p)))))
        (func (export "fio_save") (result i64)
            (i32.store (i32.const 0) (global.get $n)) (i64.const 4))
        (func (export "fio_load") (param $p i32) (param i32)
            (drop (call $helpers (i32.const 8))) (global.set $n (i32.load (local.get $p))))
        (func (export "fio_help") (param $p i32) (param $len i32) (result i64) (local $i i32) {help}))"#
    ))
    .unwrap()
}

/// Some work, and the job squared.
const HONEST: &str = "(loop $l (br_if $l (i32.lt_u (local.tee $i (i32.add (local.get $i) (i32.const 1))) (i32.const 20000))))
    (i32.store (i32.const 64) (i32.mul (i32.load (local.get $p)) (i32.load (local.get $p))))
    (i64.or (i64.shl (i64.const 64) (i64.const 32)) (i64.const 4))";
const ENDLESS: &str = "(loop $l (br $l)) (i64.const 0)";

fn start(wasm: &[u8]) -> (World, PlaySession) {
    let level = r#"{"version":5,"brushes":[{"id":"f","pos":[0,-8,0],"size":[1024,16,1024]}],"things":[{"type":"playerstart","pos":[0,40,0],"properties":{"id":"s","primary":true}}]}"#;
    let mut w = World::from_level(&fio_json::parse(level).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    s.game = Some(Box::new(Sandbox::new(wasm).unwrap()));
    (w, s)
}

fn ticks(w: &mut World, s: &mut PlaySession, n: usize) {
    for _ in 0..n {
        s.step(w, &TickInput::default());
        s.step_monster_ai(w);
    }
}

/// What the game would keep, whatever is waiting.
fn sum(s: &mut PlaySession) -> Vec<u8> {
    s.game.as_mut().unwrap().save()
}

/// The helpers' threads there are.
fn threads() -> usize {
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else { return 0 };
    tasks.flatten().filter(|t| std::fs::read_to_string(t.path().join("comm")).is_ok_and(|n| n.starts_with("fio-game-helper"))).count()
}

/// None is left, or in a moment: one that has been waited for may still be
/// in the system's list.
fn none_left() -> bool {
    (0..500).any(|_| {
        let none = threads() == 0;
        if !none {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        none
    })
}

fn resident() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|l| l.strip_prefix("VmRSS:"));
    line.and_then(|l| l.trim().trim_end_matches("kB").trim().parse::<usize>().ok()).unwrap_or(0) / 1024
}

#[test]
fn stop_in_the_middle_of_a_job_leaves_nothing() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    // (All of its 32 MB, written to, and more asked for.)
    let greedy = "(drop (memory.grow (i32.const 400))) (memory.fill (i32.const 65536) (i32.const 1) (i32.const 26000000))
        (drop (memory.grow (i32.const 30000))) (i64.const 0)";
    for help in [HONEST, ENDLESS, greedy, "(unreachable)", "(i64.const -1)"] {
        let wasm = game(help);
        let mut after = Vec::new();
        for round in 0..12 {
            let (mut w, mut s) = start(&wasm);
            // Stopped before the tick that would wait for the first jobs, and
            // after it.
            ticks(&mut w, &mut s, 1 + round % 3);
            if help == HONEST && cfg!(target_os = "linux") && std::thread::available_parallelism().is_ok_and(|n| n.get() > 1) {
                // (A thread names itself, once it has begun.)
                assert!((0..500).any(|_| threads() > 0 || std::thread::sleep(std::time::Duration::from_millis(2)) != ()));
            }
            let began = Instant::now();
            drop(s);
            assert!(began.elapsed().as_secs() < 5, "{:?}", began.elapsed());
            assert!(none_left());
            after.push(resident());
        }
        assert!(after[11] < after[3] + 64, "{after:?} MB for {help}");
    }
}

#[test]
fn a_helper_that_never_ends_ends_the_game_and_not_the_play() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let (mut w, mut s) = start(&game(ENDLESS));
    let began = Instant::now();
    ticks(&mut w, &mut s, 10);
    assert!(!s.game.as_ref().unwrap().running());
    assert!(!s.take_game_log().is_empty(), "it is said");
    assert!(began.elapsed().as_secs() < 10, "{:?}", began.elapsed());
    assert!(none_left());
}

#[test]
fn two_plays_at_once_and_a_save_loaded_over_a_job() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let wasm = game(HONEST);
    let alone = {
        let (mut w, mut s) = start(&wasm);
        ticks(&mut w, &mut s, 20);
        sum(&mut s)
    };
    let (mut w1, mut a) = start(&wasm);
    let (mut w2, mut b) = start(&wasm);
    ticks(&mut w1, &mut a, 7);
    let save = a.capture_save(&w1, "m.json", "2026-12-23T10:00:00");
    for _ in 0..13 {
        ticks(&mut w1, &mut a, 1);
        ticks(&mut w2, &mut b, 1);
    }
    assert_eq!(sum(&mut a), alone, "neither the other play nor a save is noticed");
    // `b` has jobs out: the save of the other goes over them.
    let text = fio_json::dumps(&Value::Object(save), &doc::save_layout());
    for (w, s) in [(&mut w2, &mut b), (&mut w1, &mut a)] {
        let read = doc::read_text("t.fiosave", &text).unwrap();
        s.restore_save(w, doc::plan(read, None, "m.json", true).unwrap());
        ticks(w, s, 13);
        assert_eq!(sum(s), alone, "as if it had never been stopped");
        assert!(s.game.as_ref().unwrap().running());
    }
    drop((a, b));
    assert!(none_left());
}

/// A game that asks again and again who of 4000 sees whom, all of them near,
/// among walls: it is ended by its fuel, not by the player's patience.
#[test]
fn a_crowd_asked_about_without_end_is_stopped() {
    let ask = |radius: &str, sight: u32| {
        wat::parse_str(format!(
            r#"(module
            (import "fio" "find" (func $find (param i32 i32 i32 i32) (result i32)))
            (import "fio" "near" (func $near (param i32 i32 i32 i32 f64 i32 i32 i32 i32) (result i32)))
            (memory (export "memory") 80)
            (data (i32.const 0) "monster")
            (func (export "fio_api") (result i32) (i32.const 1))
            (func (export "fio_tick") (param f64) (local $n i32)
                (local.set $n (call $find (i32.const 0) (i32.const 7) (i32.const 64) (i32.const 4000)))
                (loop $l
                    (drop (call $near (i32.const 64) (local.get $n) (i32.const 64) (local.get $n) (f64.const {radius}) (i32.const 64) (i32.const {sight}) (i32.const 65536) (i32.const 300000)))
                    (br $l))))"#
        ))
        .unwrap()
    };
    let mut things = String::from(r#"{"type":"playerstart","pos":[0,40,3000],"properties":{"id":"s","primary":true}}"#);
    for i in 0..4000 {
        things += &format!(r#",{{"type":"monster","pos":[{},70,{}],"properties":{{"id":"m{i}","name":"m{i}","disabled":true,"health":70}}}}"#, i % 63 * 8, i / 63 * 8);
    }
    let walls: String = (0..400).map(|i| format!(r#",{{"id":"w{i}","pos":[{},64,{}],"size":[2,128,20]}}"#, i % 20 * 25, i / 20 * 25)).collect();
    let level = format!(r#"{{"version":5,"brushes":[{{"id":"f","pos":[0,-8,0],"size":[8192,16,8192]}}{walls}],"things":[{things}]}}"#);
    for (radius, sight) in [("9000", 1), ("9000", 0), ("30", 1), ("1e300", 1), ("nan", 1), ("-0", 0), ("inf", 0)] {
        let mut w = World::from_level(&fio_json::parse(&level).unwrap()).unwrap();
        let mut s = PlaySession::start(&mut w).unwrap();
        s.game = Some(Box::new(Sandbox::new(&ask(radius, sight)).unwrap()));
        let began = Instant::now();
        ticks(&mut w, &mut s, 1);
        println!("radius {radius}, sight {sight}: {:?}, {:?}", began.elapsed(), s.take_game_log());
        assert!(!s.game.as_ref().unwrap().running());
        assert!(began.elapsed().as_secs() < 20);
    }
}

/// The game's part of a save damaged, or another game's: the play goes on,
/// and can be saved again.
#[test]
fn a_damaged_or_foreign_part_of_the_game_does_no_harm() {
    let _alone = ALONE.lock().unwrap_or_else(|e| e.into_inner());
    let wasm = game(HONEST);
    let (mut w, mut s) = start(&wasm);
    ticks(&mut w, &mut s, 5);
    let save = s.capture_save(&w, "m.json", "2026-12-23T10:00:00");
    let long = "A".repeat(4 << 20);
    let vast = "A".repeat(24 << 20);
    let mut many = String::from("[");
    for i in 0..200_000 {
        many += &format!("[\"s{i}\",\"o\"],");
    }
    many += "[]]";
    let odd = ["null", "0", "-1.5", "1e308", "true", "\"\"", "\"!\"", "\"AAA\"", "\"AAAA=\"", "\"\u{e9}\"", "[]", "{}", "[[]]", "[[1,2],[\"a\",\"b\",\"c\"],[\"\",\"\"]]"];
    let mut parts: Vec<(&str, String)> = Vec::new();
    for key in ["state", "ticks", "random", "listens", "events"] {
        parts.extend(odd.iter().map(|v| (key, v.to_string())));
    }
    parts.extend([("state", format!("\"{long}\"")), ("state", format!("\"{vast}\"")), ("listens", many.clone()), ("events", many)]);
    let began = Instant::now();
    for (key, value) in parts {
        let mut hurt = save.clone();
        let mut at = hurt.get_mut("runtime").unwrap().as_object_mut().unwrap();
        for k in ["rust", "game"] {
            at = at.get_mut(k).unwrap().as_object_mut().unwrap();
        }
        assert!(at.get("state").is_some());
        at.insert(key, fio_json::parse(&value).unwrap());
        let (mut w, mut s) = start(&wasm);
        ticks(&mut w, &mut s, 3);
        let one = Instant::now();
        s.restore_save(&mut w, doc::plan(hurt, None, "m.json", true).unwrap());
        ticks(&mut w, &mut s, 3);
        let again = s.capture_save(&w, "m.json", "2026-12-23T10:00:01");
        let _ = fio_json::dumps(&Value::Object(again), &doc::save_layout());
        if one.elapsed().as_millis() > 500 {
            println!("{key}, {} bytes: {:?}", value.len(), one.elapsed());
        }
    }
    println!("{:?}", began.elapsed());
    assert!(began.elapsed().as_secs() < 60);
    drop((w, s));
    assert!(none_left());
}

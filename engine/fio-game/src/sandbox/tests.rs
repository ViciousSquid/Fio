//! Modules made to get out, to take the machine down, or to be merely wrong.

use super::*;
use crate::testing::{MockFiles, MockHost};
use crate::{Near, NearAnswer, RayHit};

/// Every import, by the name it has in Fio.
const IMPORTS: &str = r#"
    (import "fio" "find" (func $find (param i32 i32 i32 i32) (result i32)))
    (import "fio" "position" (func $position (param i32 i32) (result i32)))
    (import "fio" "positions" (func $positions (param i32 i32 i32) (result i32)))
    (import "fio" "property" (func $property (param i32 i32 i32 i32 i32) (result i32)))
    (import "fio" "set_property" (func $set_property (param i32 i32 i32 i32 i32) (result i32)))
    (import "fio" "value" (func $value (param i32 i32 i32 i32 i32) (result i32)))
    (import "fio" "input" (func $input (param i32 i32 i32 i32 i32) (result i32)))
    (import "fio" "command" (func $command (param i32 i32) (result i32)))
    (import "fio" "walk" (func $walk (param i32 f64 f64 f64) (result i32)))
    (import "fio" "ray" (func $ray (param i32 i32 i32) (result i32)))
    (import "fio" "listen" (func $listen (param i32 i32 i32) (result i32)))
    (import "fio" "log" (func $log (param i32 i32) (result i32)))
    (import "fio" "random" (func $random (result f64)))
    (import "fio" "time" (func $time (result f64)))
    (import "fio" "remembered" (func $remembered (param i32 i32) (result i32)))
    (import "fio" "remember" (func $remember (param i32 i32) (result i32)))
    (import "fio" "object" (func $object (param i32 i32) (result i32)))
    (import "fio" "name" (func $name (param i32 i32 i32) (result i32)))
    (import "fio" "answer" (func $answer (param i32 i32) (result i32)))
    (import "fio" "data_names" (func $data_names (param i32 i32 i32) (result i32)))
    (import "fio" "data_size" (func $data_size (param i32 i32) (result i32)))
    (import "fio" "data_read" (func $data_read (param i32 i32 i32 i32 i32) (result i32)))
    (import "fio" "near" (func $near (param i32 i32 i32 i32 f64 i32 i32 i32 i32) (result i32)))
    (import "fio" "helpers" (func $helpers (param i32) (result i32)))
    (import "fio" "give" (func $give (param i32 i32 i32) (result i32)))"#;

/// A module of all the imports, one page of memory, `fio_api`, a
/// `fio_alloc` that always gives 1024, and `body`.
fn module(body: &str) -> Vec<u8> {
    wat::parse_str(module_text(body)).unwrap()
}

fn module_text(body: &str) -> String {
    format!(
        r#"(module {IMPORTS}
        (memory (export "memory") 1)
        (func (export "fio_api") (result i32) (i32.const 1))
        (func (export "fio_alloc") (param i32) (result i32) (i32.const 1024))
        {body})"#
    )
}

fn sandbox(body: &str) -> Sandbox {
    Sandbox::new(&module(body)).unwrap()
}

/// Why a module is refused.
fn refused(wasm: &[u8]) -> String {
    Sandbox::new(wasm).err().expect("the module was taken")
}

fn refused_text(text: &str) -> String {
    refused(&wat::parse_str(text).unwrap())
}

/// Start `body`, which has to stop for `why`; and stay stopped.
fn stops(body: &str, why: &str) {
    let mut game = sandbox(body);
    let mut host = MockHost::with_monsters(2);
    game.start(&mut host);
    if game.running() {
        game.tick(&mut host, 0.016);
    }
    stopped(&mut game, why);
}

fn stopped(game: &mut Sandbox, why: &str) {
    assert!(!game.running(), "still running, not: {why}");
    let fault = game.take_fault().unwrap();
    assert!(fault.contains(why), "{fault:?} is not about {why:?}");
    assert_eq!(game.take_fault(), None);
    // Nothing it is asked now does anything.
    let mut host = MockHost::default();
    game.start(&mut host);
    game.tick(&mut host, 0.016);
    game.event(&mut host, &key("a"));
    game.load(&mut host, b"x");
    assert_eq!(game.save(), b"");
    assert_eq!(game.before_hit(&hit(7.0)), 7.0);
    assert!(!game.minds_hits() && !game.running());
    assert_eq!((game.take_fault(), host), (None, MockHost::default()));
}

fn key(key: &str) -> Event {
    Event::Key {
        player: "!player".into(),
        key: key.into(),
        down: true,
    }
}

fn hit(damage: f64) -> Hit {
    Hit {
        victim: "!player".into(),
        attacker: String::new(),
        kind: "melee",
        weapon: "club".into(),
        damage,
        health: 100.0,
        from: [1.0, 2.0, 3.0],
    }
}

// --- What a module may be ---

#[test]
fn imports_other_than_fios_are_refused_by_name() {
    let import = |what: &str| refused_text(&format!("(module (import {what}))"));
    assert!(import(r#""wasi_snapshot_preview1" "fd_write" (func)"#)
        .contains("`wasi_snapshot_preview1.fd_write`"));
    assert!(import(r#""env" "log" (func)"#).contains("`env.log`"));
    assert!(import(r#""fio" "open_file" (func)"#).contains("`fio.open_file`"));
    assert!(import(r#""fio" "log" (memory 1)"#).contains("other than a function"));
    assert!(import(r#""fio" "log" (global i32)"#).contains("other than a function"));
    assert!(import(r#""fio" "log" (func (param i64))"#).contains("log"));
    // A name cannot write what it likes in the console.
    let odd = import(r#""a\1b[31m" "b\0a" (func)"#);
    assert!(!odd.contains(char::is_control), "{odd:?}");
    let long = import(&format!(r#""{}" "b" (func)"#, "x".repeat(50_000)));
    assert!(long.len() < 300);
}

/// What is remembered goes in and comes out whole, a long one by `answer`;
/// too much, or no text, is not taken and what there was stays.
#[test]
fn a_game_remembers() {
    let start = r#"(data (i32.const 0) "won 3") (func (export "fio_start")
        (i32.store (i32.const 100) (call $remembered (i32.const 200) (i32.const 3)))
        (drop (call $answer (i32.const 200) (i32.const 50)))
        (drop (call $log (i32.const 200) (i32.load (i32.const 100))))
        (drop (call $remember (i32.const 0) (i32.const 5)))
        (i32.store8 (i32.const 300) (i32.const 255))
        (if (call $remember (i32.const 300) (i32.const 1)) (then unreachable)))"#;
    let mut host = MockHost { memory: "lost 12".into(), ..Default::default() };
    let mut game = sandbox(start);
    game.start(&mut host);
    assert!(game.running(), "{:?}", game.take_fault());
    assert_eq!((host.log.join(""), &*host.memory), ("lost 12".into(), "won 3"));
}

#[test]
fn the_names_checked_are_the_names_defined() {
    // `module` imports every one, and `new` finds every one defined.
    assert_eq!(IMPORTS.matches("(import").count(), calls::NAMES.len());
    assert!(calls::NAMES
        .iter()
        .all(|n| IMPORTS.contains(&format!("\"{n}\""))));
    sandbox("");
}

#[test]
fn exports_of_the_wrong_type_are_refused_by_name() {
    let with = |body: &str| refused(&module(body));
    assert!(with(r#"(func (export "fio_tick"))"#).contains("`fio_tick`"));
    assert!(with(r#"(func (export "fio_tick") (param f32))"#).contains("`fio_tick`"));
    assert!(
        with(r#"(func (export "fio_save") (result i32) (i32.const 0))"#).contains("`fio_save`")
    );
    assert!(with(r#"(global (export "fio_start") i32 (i32.const 0))"#).contains("`fio_start`"));
    assert!(with(r#"(func (export "fio_strat"))"#).contains("`fio_strat`"));
    let alone = |body: &str| refused_text(&format!("(module {body})"));
    assert!(alone(r#"(memory (export "memory") 1)"#).contains("fio_api"));
    assert!(alone(r#"(func (export "fio_api") (result i32) (i32.const 1))"#).contains("memory"));
    assert!(alone(
        r#"(func (export "memory")) (func (export "fio_api") (result i32) (i32.const 1))"#
    )
    .contains("memory"));
    let api = |n: &str| {
        alone(&format!(
            r#"(memory (export "memory") 1) (func (export "fio_api") (result i32) {n})"#
        ))
    };
    assert!(api("(i32.const 2)").contains("version 2"));
    assert!(api("(loop $l (br $l)) (i32.const 1)").contains("more work"));
    assert!(api("unreachable").contains("gave up"));
    assert!(alone(
        r#"(memory (export "memory") 1) (func (export "fio_api") (result i32) (i32.const 1))
        (func (export "fio_load") (param i32 i32))"#
    )
    .contains("fio_alloc"));
}

#[test]
fn a_start_section_is_refused_before_it_can_loop() {
    let why = refused_text("(module (func $s (loop $l (br $l))) (start $s))");
    assert!(why.contains("start section"), "{why}");
}

#[test]
fn proposals_left_out_are_refused() {
    for body in [
        "(func (result v128) (v128.const i32x4 0 0 0 0))",
        "(memory i64 1)",
        "(memory 1) (memory 1)",
        "(memory 1 1 shared)",
        "(func (result externref) (ref.null extern))",
        "(table 1 funcref) (func (result i32) (table.grow (ref.null func) (i32.const 1)))",
        "(table 1 funcref) (table 1 funcref)",
        "(func $f (return_call $f))",
        "(func (result i32 i32) (i32.const 1) (i32.const 2))",
        "(tag $t) (func (throw $t))",
        "(type (struct))",
    ] {
        let why = refused_text(&format!("(module {body})"));
        assert!(
            why.contains("not a valid WebAssembly module"),
            "{body}: {why}"
        );
    }
    assert!(refused_text("(component)").contains("not a"));
}

#[test]
fn a_module_too_large_in_any_way_is_refused_quickly() {
    let begun = Instant::now();
    let too = |what: &str, body: String| {
        let why = refused_text(&format!("(module {body})"));
        assert!(why.contains(what), "{what}: {why}");
    };
    too("pages of memory", "(memory 1025)".into());
    too("pages of memory", "(memory 65536)".into());
    too("table items", "(table 60001 funcref)".into());
    too("table items", "(table 4294967295 funcref)".into());
    too(
        "table items",
        format!(
            "(table 1 funcref) (func $f) (elem (i32.const 0) func {})",
            "$f ".repeat(60_001)
        ),
    );
    too("functions", "(func)".repeat(limits::FUNCTIONS as usize + 1));
    too("globals", "(global i32 (i32.const 0))".repeat(1_001));
    too(
        "types",
        (0..2_001)
            .map(|i| format!("(type (func (param {})))", bits(i)))
            .collect(),
    );
    too(
        "parameters",
        format!("(func (param {}))", "i32 ".repeat(33)),
    );
    too(
        "variables",
        format!("(func (local {}))", "i32 ".repeat(10_001)),
    );
    too(
        "blocks",
        format!("(func {} {})", "block ".repeat(2_001), "end ".repeat(2_001)),
    );
    too(
        "values",
        format!(
            "(func {} {})",
            "i32.const 1 ".repeat(501),
            "drop ".repeat(501)
        ),
    );
    too(
        "data segments",
        format!("(memory 1) {}", r#"(data "x")"#.repeat(1_001)),
    );
    too(
        "exports",
        format!(
            "(func $f) {}",
            (0..1_001)
                .map(|i| format!(r#"(export "{i}" (func $f))"#))
                .collect::<String>()
        ),
    );
    too(
        "imports",
        r#"(import "fio" "time" (func (result f64)))"#.repeat(65),
    );
    let all = limits::ALL_LOCALS as usize / limits::LOCALS as usize;
    let why = refused(&with_variables(all + 1, &[]));
    assert!(why.contains("variables in all"), "{why}");
    assert!(Sandbox::new(&with_variables(all, &[])).is_ok());
    let large = with_variables(2, &[1; limits::MODULE_BYTES / 2]);
    assert!(refused(&large).contains("too large"));
    assert!(begun.elapsed().as_secs() < 60);
}

/// Neither the gate nor the interpreter refuses what the limits allow.
#[test]
fn a_module_as_large_as_the_limits_is_taken() {
    let more = limits::FUNCTIONS as usize - 1;
    let wasm = wat::parse_str(format!(
        r#"(module (memory (export "memory") 1) (func (export "fio_api") (result i32) (i32.const 1)) {} {})"#,
        "(func)".repeat(more),
        "(global i32 (i32.const 0))".repeat(limits::GLOBALS as usize),
    ))
    .unwrap();
    assert_eq!(Sandbox::new(&wasm).err(), None);
}

/// A list of types that no other number gives.
fn bits(n: u32) -> String {
    (0..12)
        .map(|i| if n >> i & 1 == 1 { "i32 " } else { "i64 " })
        .collect()
}

/// Lists said to be long, in a module of a few bytes.
#[test]
fn a_count_that_lies_is_refused() {
    for section in [1u8, 2, 3, 4, 5, 6, 7, 9, 10, 11, 12] {
        for count in [&[0xff, 0xff, 0xff, 0xff, 0x0f][..], &[0xe8, 0x07], &[0x80]] {
            let mut wasm = b"\0asm\x01\0\0\0".to_vec();
            wasm.push(section);
            wasm.push(count.len() as u8);
            wasm.extend(count);
            refused(&wasm);
        }
    }
}

#[test]
fn malformed_and_cut_short_modules_are_refused() {
    for bytes in [
        &b""[..],
        b"\0",
        b"\0asm",
        b"not wasm at all",
        b"\0asm\x02\0\0\0",
        b"MZ\x90\0",
        &[0xff; 4096],
    ] {
        refused(bytes);
    }
    let whole = module(BUSY);
    assert!(Sandbox::new(&whole).is_ok());
    for end in 0..whole.len() {
        // Cut between two sections it may still be a module; never a panic.
        let _ = Sandbox::new(&whole[..end]);
    }
    let after_the_end = [&whole[..], b"\0asm"].concat();
    refused(&after_the_end);
    // One function, with operators after its end: wasmi 2.0.6 panics on it,
    // and must not be given it.
    let after_a_function =
        b"\0asm\x01\0\0\0\x01\x04\x01\x60\0\0\x03\x02\x01\0\x0a\x06\x01\x04\0\x0b\x01\x0b";
    assert!(refused(after_a_function).contains("not a valid WebAssembly module"));
}

// --- What stops a module ---

#[test]
fn endless_work_stops() {
    let endless = "(loop $l (br $l))";
    stops(
        &format!(r#"(func (export "fio_start") {endless})"#),
        "start: it did more work than it may",
    );
    stops(
        &format!(r#"(func (export "fio_tick") (param f64) {endless})"#),
        "tick: it did more work than it may",
    );
    // Work with no loop in it: a chain of functions that each call the next twice.
    let mut chain = String::from("(func $f0 (nop))");
    for i in 1..40 {
        chain += &format!("(func $f{i} (call $f{0}) (call $f{0}))", i - 1);
    }
    stops(
        &format!(r#"{chain} (func (export "fio_start") (call $f39))"#),
        "more work",
    );
    // And work that is few instructions, each a large one.
    stops(
        r#"(func (export "fio_start") (loop $l
            (memory.fill (i32.const 0) (i32.const 1) (i32.const 65536)) (br $l)))"#,
        "more work",
    );
    for (export, params) in [
        ("fio_event", "(param i32 i32 i32 i32 i32 i32)"),
        ("fio_load", "(param i32 i32)"),
    ] {
        let mut game = sandbox(&format!(r#"(func (export "{export}") {params} {endless})"#));
        let mut host = MockHost::default();
        game.event(&mut host, &key("w"));
        game.load(&mut host, b"kept");
        stopped(&mut game, "more work");
    }
    let mut game = sandbox(&format!(
        r#"(func (export "fio_save") (result i64) {endless} (i64.const 0))"#
    ));
    assert_eq!(game.save(), b"");
    stopped(&mut game, "save: it did more work");
}

/// It says why once, though what stopped it took long as well.
#[test]
fn a_slow_end_is_not_a_second_one() {
    let mut game = sandbox(r#"(func (export "fio_tick") (param f64) unreachable)"#);
    game.slow = 2 * limits::LONGEST;
    game.tick(&mut MockHost::default(), 0.016);
    stopped(&mut game, "tick: it gave up");
}

/// A tick's events share its budget: they stop it together, not each alone.
#[test]
fn many_events_do_not_have_many_budgets() {
    let mut game = sandbox(
        r#"(func (export "fio_event") (param i32 i32 i32 i32 i32 i32) (local $n i32)
            (loop $l (br_if $l (i32.lt_u (local.tee $n (i32.add (local.get $n) (i32.const 1))) (i32.const 400000)))))"#,
    );
    let mut host = MockHost::default();
    let taken = |game: &mut Sandbox, host: &mut MockHost| {
        (0..100)
            .take_while(|_| {
                game.event(host, &key("w"));
                game.running()
            })
            .count()
    };
    for _ in 0..3 {
        game.event(&mut host, &key("w"));
        game.tick(&mut host, 0.016);
    }
    assert!(game.running(), "a new tick has a new budget");
    assert!((2..20).contains(&taken(&mut game, &mut host)));
    stopped(&mut game, "more work");
}

#[test]
fn deep_recursion_stops() {
    stops(r#"(func $f (export "fio_start") (call $f))"#, "too deep");
    stops(
        &format!(
            r#"(func $f (param i64) (local {}) (call $f (local.get 0)))
            (func (export "fio_start") (call $f (i64.const 1)))"#,
            "i64 ".repeat(5_000)
        ),
        "too deep",
    );
    stops(
        r#"(table 1 funcref) (elem (i32.const 0) $f) (type $t (func))
        (func $f (export "fio_start") (call_indirect (type $t) (i32.const 0)))"#,
        "too deep",
    );
    // Also on a small native stack.
    let small = std::thread::Builder::new().stack_size(512 << 10);
    small
        .spawn(|| stops(r#"(func $f (export "fio_start") (call $f))"#, "too deep"))
        .unwrap()
        .join()
        .unwrap();
}

#[test]
fn memory_stops_growing_at_its_limit() {
    let mut game = sandbox(
        r#"(func (export "fio_start")
            (loop $l (br_if $l (i32.ne (memory.grow (i32.const 1)) (i32.const -1))))
            (drop (memory.grow (i32.const 65535))) (drop (memory.grow (i32.const -1))))
        (func (export "fio_save") (result i64) (i32.store (i32.const 0) (memory.size)) (i64.const 4))"#,
    );
    let mut host = MockHost::default();
    game.start(&mut host);
    assert_eq!(game.save(), 1024u32.to_le_bytes());
    assert!(game.running());
}

#[test]
fn its_own_traps_stop_it() {
    let start = |body: &str| format!(r#"(func (export "fio_start") {body})"#);
    stops(&start("unreachable"), "gave up");
    stops(
        &start("(drop (i32.div_s (i32.const 1) (i32.const 0)))"),
        "divided by zero",
    );
    stops(
        &start("(drop (i32.div_s (i32.const -2147483648) (i32.const -1)))"),
        "did not fit",
    );
    stops(
        &start("(drop (i32.trunc_f64_s (f64.const nan)))"),
        "did not fit",
    );
    stops(
        &start("(drop (i32.load (i32.const 65533)))"),
        "memory it does not have",
    );
    stops(
        &start("(drop (i64.load offset=4294967295 (i32.const -1)))"),
        "memory it does not have",
    );
    stops(
        &start("(memory.fill (i32.const 1) (i32.const 0) (i32.const -1))"),
        "memory it does not have",
    );
    stops(
        &format!(
            "(table 1 funcref) (type $t (func)) {}",
            start("(call_indirect (type $t) (i32.const 0))")
        ),
        "not there",
    );
    stops(
        &format!(
            "(table 1 funcref) (type $t (func)) {}",
            start("(call_indirect (type $t) (i32.const -1))")
        ),
        "not there",
    );
    let data = refused(&module(r#"(data (i32.const 65535) "ab")"#));
    assert!(data.contains("set up"), "{data}");
}

/// Every pointer of every import, given places that are not its own.
#[test]
fn a_pointer_outside_its_memory_stops_it() {
    // $W: a wild place; the rest is right.
    let calls = [
        "$find (WILD (i32.const 0) (i32.const 1))",
        "$find (i32.const 0) (i32.const 0) WILD8",
        "$position (i32.const 1) W1",
        "$positions WILD8 (i32.const 0)",
        "$positions (i32.const 0) (i32.const 1) W1",
        "$property (i32.const 1) WILD (i32.const 0) (i32.const 8)",
        "$property (i32.const 1) (i32.const 0) (i32.const 1) WILD",
        "$set_property (i32.const 1) WILD (i32.const 0) (i32.const 1)",
        "$set_property (i32.const 1) (i32.const 0) (i32.const 1) WILD",
        "$value (i32.const 1) WILD (i32.const 0) (i32.const 8)",
        "$value (i32.const 1) (i32.const 0) (i32.const 1) WILD",
        "$input (i32.const 1) WILD (i32.const 0) (i32.const 1)",
        "$input (i32.const 1) (i32.const 0) (i32.const 1) WILD",
        "$command WILD",
        "$ray W1 (i32.const 0) (i32.const 0)",
        "$ray (i32.const 0) (i32.const 0) W1",
        "$listen (i32.const 0) WILD",
        "$log WILD",
        "$object WILD",
        "$name (i32.const 1) WILD",
        "$answer WILD",
        "$data_names (i32.const 0) WILD",
        "$near WILD8 (i32.const 0) (i32.const 1) (f64.const 1) (i32.const 1) (i32.const 0) (i32.const 0) (i32.const 1)",
        "$near (i32.const 0) (i32.const 1) WILD8 (f64.const 1) (i32.const 1) (i32.const 1) (i32.const 0) (i32.const 1)",
        "$near (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 1) (f64.const 1) (i32.const 1) (i32.const 0) WILD",
        "$give (i32.const 0) WILD",
        "$data_size WILD",
        "$data_read WILD (i32.const 0) (i32.const 0) (i32.const 1)",
        "$data_read (i32.const 0) (i32.const 1) (i32.const 0) WILD",
    ];
    let wild = [
        (65_536, 1),
        (65_535, 2),
        (-1, 1),
        (-1, -1),
        (0, -1),
        (1, -1),
        (i32::MIN, i32::MIN),
        (0, 65_537),
        (i32::MAX, i32::MAX),
    ];
    for call in calls {
        for (at, len) in wild {
            let one = [65_535, -1, i32::MIN, i32::MAX, 65_536][(at as u32 % 5) as usize];
            let call = call
                .replace("(WILD", "WILD")
                .replace("(i32.const 1))", "(i32.const 1)")
                .replace("WILD8", &format!("(i32.const {at}) (i32.const {len})"))
                .replace("WILD", &format!("(i32.const {at}) (i32.const {len})"))
                .replace("W1", &format!("(i32.const {one})"));
            // A length in handles: 2 of them do not fit where 2 bytes do not.
            stops(
                &format!(r#"(func (export "fio_start") (drop (call {call})))"#),
                "outside its memory",
            );
            // No less when there is no world to ask.
            let mut game = sandbox(&format!(
                r#"(func (export "fio_save") (result i64) (drop (call {call})) (i64.const 0))"#
            ));
            game.save();
            stopped(&mut game, "outside its memory");
        }
    }
}

#[test]
fn a_bad_answer_of_its_own_functions_stops_it() {
    for (at, len) in [
        (65_536u64, 1u64),
        (0, 65_537),
        (0xffff_ffff, 0xffff_ffff),
        (65_535, 2),
        (0x8000_0000, 0x8000_0000),
    ] {
        let mut game = sandbox(&format!(
            r#"(func (export "fio_save") (result i64) (i64.const {}))"#,
            (at << 32 | len) as i64
        ));
        assert_eq!(game.save(), b"");
        stopped(&mut game, "outside its memory");
    }
    for (at, why) in [
        (-1, "outside its memory"),
        (65_536, "outside its memory"),
        (65_535, "outside its memory"),
        (0, "no room"),
    ] {
        let wasm = wat::parse_str(format!(
            r#"(module (memory (export "memory") 1) (func (export "fio_api") (result i32) (i32.const 1))
            (func (export "fio_alloc") (param i32) (result i32) (i32.const {at}))
            (func (export "fio_event") (param i32 i32 i32 i32 i32 i32))
            (func (export "fio_load") (param i32 i32))
            (func (export "fio_before_hit") (param i32 i32 i32 i32 i32 f64 f64 f64 f64 f64) (result f64) (f64.const 0)))"#
        ))
        .unwrap();
        let mut host = MockHost::default();
        let first = Sandbox::new(&wasm).unwrap();
        let mut game = first.fresh().unwrap();
        game.event(&mut host, &key("jump"));
        stopped(&mut game, why);
        let mut game = first.fresh().unwrap();
        game.load(&mut host, b"state");
        stopped(&mut game, why);
        let mut game = first.fresh().unwrap();
        assert_eq!(game.before_hit(&hit(5.0)), 5.0, "a hit lands as it was");
        stopped(&mut game, why);
    }
}

#[test]
fn a_saved_state_has_a_limit() {
    let save = |bytes: usize| {
        let mut game = sandbox(&format!(
            r#"(func (export "fio_start") (drop (memory.grow (i32.const 300))))
            (func (export "fio_save") (result i64) (i64.const {bytes}))
            (func (export "fio_load") (param i32 i32))"#
        ));
        game.start(&mut MockHost::default());
        (game.save().len(), game)
    };
    let (len, mut game) = save(limits::STATE_BYTES);
    assert!(len == limits::STATE_BYTES && game.running());
    game.load(&mut MockHost::default(), &vec![1; limits::STATE_BYTES]);
    assert!(game.running());
    game.load(&mut MockHost::default(), &vec![1; limits::STATE_BYTES + 1]);
    stopped(&mut game, "over 16777216 bytes");
    let (len, mut game) = save(limits::STATE_BYTES + 1);
    assert_eq!(len, 0);
    stopped(&mut game, "over 16777216 bytes");
}

// --- Floods ---

/// A tick that makes `call` over and over.
fn flood(call: &str) -> String {
    format!(
        r#"(data (i32.const 0) "monsterx") (data (i32.const 40000) "Nearest:monster") (func (export "fio_tick") (param f64) (loop $l (drop (call {call})) (br $l)))"#
    )
}

#[test]
fn a_flood_of_calls_stops() {
    stops(&flood("$time"), "more than 50000 things");
    for call in [
        "$find (i32.const 0) (i32.const 7) (i32.const 0) (i32.const 2)",
        "$command (i32.const 0) (i32.const 7)",
        "$walk (i32.const 1) (f64.const 1) (f64.const 1) (f64.const 1)",
        "$input (i32.const 1) (i32.const 0) (i32.const 7) (i32.const 0) (i32.const 4096)",
        "$log (i32.const 0) (i32.const 4096)",
        "$listen (i32.const 0) (i32.const 0) (i32.const 7)",
        "$positions (i32.const 0) (i32.const 2000) (i32.const 8192)",
        "$value (i32.const 1) (i32.const 40000) (i32.const 15) (i32.const 0) (i32.const 0)",
    ] {
        let mut game = sandbox(&flood(call));
        let mut host = MockHost::with_monsters(2);
        game.tick(&mut host, 0.016);
        let asked = host.calls.len();
        assert!(asked < 5_000, "{call}: {asked}");
        stopped(&mut game, "more work");
    }
}

/// A world so big that looking through it takes 5 ms.
struct Big;

#[rustfmt::skip]
impl Host for Big {
    fn find(&mut self, _: &str) -> Vec<String> {
        // (Not a sleep: macOS sleeps several times as long as it is asked.)
        let t = Instant::now();
        while t.elapsed() < Duration::from_millis(5) { std::hint::spin_loop() }
        Vec::new()
    }
    fn count(&mut self, _: &str) -> usize { 0 }
    fn position(&mut self, _: &str) -> Option<[f64; 3]> { None }
    fn property(&mut self, _: &str, _: &str) -> Option<String> { None }
    fn set_property(&mut self, _: &str, _: &str, _: &str) -> bool { false }
    fn value(&mut self, _: &str, _: &str) -> Option<String> { None }
    fn input(&mut self, _: &str, _: &str, _: &str) -> bool { false }
    fn command(&mut self, _: &str) -> bool { false }
    fn walk(&mut self, _: &str, _: f64, _: f64, _: f64) -> bool { false }
    fn ray(&mut self, _: [f64; 3], _: [f64; 3], _: &str) -> Option<RayHit> { None }
    fn near(&mut self, _: &[String], _: &[String], _: f64, _: u32, _: bool) -> NearAnswer { NearAnswer::default() }
    fn listen(&mut self, _: &str, _: &str) {}
    fn log(&mut self, _: &str) {}
    fn random(&mut self) -> f64 { 0.0 }
    fn time(&mut self) -> f64 { 0.0 }
    fn remembered(&mut self) -> String { String::new() }
    fn remember(&mut self, _: &str) {}
}

/// Everything there is, as often as an event or a tick asks: no list is made
/// that was not paid for first.
#[test]
fn a_list_too_dear_for_the_fuel_left_is_never_made() {
    struct Lists(Still, usize);
    #[rustfmt::skip]
    impl Host for Lists {
        fn find(&mut self, kind: &str) -> Vec<String> { self.1 += 1; self.0.find(kind) }
        fn count(&mut self, kind: &str) -> usize { self.0.count(kind) }
        fn position(&mut self, _: &str) -> Option<[f64; 3]> { None }
        fn property(&mut self, _: &str, _: &str) -> Option<String> { None }
        fn set_property(&mut self, _: &str, _: &str, _: &str) -> bool { false }
        fn value(&mut self, _: &str, _: &str) -> Option<String> { None }
        fn input(&mut self, _: &str, _: &str, _: &str) -> bool { false }
        fn command(&mut self, _: &str) -> bool { false }
        fn walk(&mut self, _: &str, _: f64, _: f64, _: f64) -> bool { false }
        fn ray(&mut self, _: [f64; 3], _: [f64; 3], _: &str) -> Option<RayHit> { None }
        fn near(&mut self, _: &[String], _: &[String], _: f64, _: u32, _: bool) -> NearAnswer { NearAnswer::default() }
        fn listen(&mut self, _: &str, _: &str) {}
        fn log(&mut self, _: &str) {}
        fn random(&mut self) -> f64 { 0.0 }
        fn time(&mut self) -> f64 { 0.0 }
        fn remembered(&mut self) -> String { String::new() }
        fn remember(&mut self, _: &str) {}
    }
    let all = "$find (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0)";
    let names = || Still((0..limits::FOUND).map(|i| format!("m{i}")).collect());
    let mut game = sandbox(&flood(all));
    let mut host = Lists(names(), 0);
    game.tick(&mut host, 0.016);
    assert_eq!(host.1 as u64, limits::FUEL_TICK / (limits::FOUND as u64 * limits::cost::FOUND + limits::cost::FIND));
    stopped(&mut game, "more work");
    let mut game = sandbox(&format!(
        r#"(func (export "fio_event") (param i32 i32 i32 i32 i32 i32) (drop (call {all})))"#
    ));
    let mut host = Lists(names(), 0);
    game.event(&mut host, &key("jump"));
    assert_eq!(host.1, 0);
    stopped(&mut game, "more work");
}

/// `n` looks through the world, which fuel alone allows 2,000 of in a tick.
fn looks(export: &str, n: u32) -> Sandbox {
    sandbox(&format!(
        r#"(func (export "{export}") {} (local $i i32)
            (loop $l
                (drop (call $find (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 0)))
                (local.set $i (i32.add (local.get $i) (i32.const 1)))
                (br_if $l (i32.lt_u (local.get $i) (i32.const {n})))))"#,
        if export == "fio_tick" {
            "(param f64)"
        } else {
            ""
        }
    ))
}

#[test]
fn what_costs_fio_more_than_fuel_says_is_stopped_by_the_clock() {
    // One tick that would take 9 s, and a start that would take 60.
    for (export, n, most) in [("fio_tick", 1_900, 4), ("fio_start", 12_000, 9)] {
        let mut game = looks(export, n);
        let t = Instant::now();
        game.start(&mut Big);
        game.tick(&mut Big, 0.016);
        assert!(
            !game.running() && t.elapsed() < Duration::from_secs(most),
            "{export} {:?}",
            t.elapsed()
        );
        assert!(game.take_fault().unwrap().contains(TOO_SLOW));
    }
    // Every tick slow, none very: not for ever.
    let mut game = looks("fio_tick", 100);
    let ticks = (0..100)
        .take_while(|_| {
            game.tick(&mut Big, 0.016);
            game.running()
        })
        .count();
    assert!((2..12).contains(&ticks), "{ticks}");
    assert!(game.take_fault().unwrap().contains(TOO_SLOW));
    // A machine busy now and then ends nothing.
    let (mut now_and_then, mut quick) = (looks("fio_tick", 80), 0);
    for _ in 0..4 {
        now_and_then.tick(&mut Big, 0.016);
        now_and_then.refill();
        quick += u32::from(now_and_then.running());
    }
    assert_eq!(quick, 4);
}

#[test]
fn a_flood_of_lines_is_cut_and_said_to_be() {
    let mut game = sandbox(
        r#"(data (i32.const 0) "li\1b[2J\0ane")
        (func (export "fio_tick") (param f64) (local $n i32)
            (loop $l (drop (call $log (i32.const 0) (i32.const 9)))
                (br_if $l (i32.lt_u (local.tee $n (i32.add (local.get $n) (i32.const 1))) (i32.const 1000)))))"#,
    );
    let mut host = MockHost::default();
    for tick in 1..=2 {
        game.tick(&mut host, 0.016);
        assert_eq!(host.log.len(), tick * (limits::LOG_LINES as usize + 1));
    }
    assert!(game.running());
    assert_eq!(host.log[0], "li [2J ne");
    assert!(host.log[limits::LOG_LINES as usize].contains("more lines"));
}

/// Things that would be kept outside the module's memory.
#[test]
fn what_is_kept_for_it_has_a_limit() {
    // 5000 names a tick, each a new one: the text at 8 counts up.
    let counting = |ticks: usize, call: &str| {
        let mut game = sandbox(&format!(
            r#"(global $n (mut i32) (i32.const 0))
            (func (export "fio_start") (drop (call $object (i32.const 100) (i32.const 1))))
            (func (export "fio_tick") (param f64) (local $i i32)
              (loop $l
                (global.set $n (i32.add (global.get $n) (i32.const 1)))
                (i32.store (i32.const 8) (i32.and (global.get $n) (i32.const 0x7f7f7f7f)))
                (i32.store (i32.const 12) (i32.and (i32.shr_u (global.get $n) (i32.const 7)) (i32.const 0x7f7f7f7f)))
                (drop {call})
                (br_if $l (i32.lt_u (local.tee $i (i32.add (local.get $i) (i32.const 1))) (i32.const 1500)))))
            (data (i32.const 100) "{}")"#,
            "x".repeat(300)
        ));
        let thing = crate::testing::MockObject {
            id: "x".into(),
            ..Default::default()
        };
        let mut host = MockHost {
            objects: vec![thing],
            ..Default::default()
        };
        game.start(&mut host);
        for _ in 0..ticks {
            game.tick(&mut host, 0.016);
        }
        (game, host)
    };
    let (mut game, _) = counting(200, "(call $object (i32.const 8) (i32.const 8))");
    stopped(&mut game, "200000 objects");
    let write = "(call $set_property (i32.const 1) (i32.const 8) (i32.const 8) (i32.const 100) (i32.const 4000))";
    let (mut game, host) = counting(20, write);
    stopped(&mut game, "properties it has set");
    assert!(
        host.objects[0]
            .properties
            .values()
            .map(String::len)
            .sum::<usize>()
            <= limits::WRITTEN
    );
    let (game, host) = counting(
        3,
        "(call $listen (i32.const 0) (i32.const 8) (i32.const 8))",
    );
    assert!(game.running());
    assert_eq!(host.calls.len(), limits::LISTENS);
}

// --- Plain refusals ---

/// Run `start`, a function's body that leaves an i32, and give that.
fn answer(host: &mut MockHost, data: &str, body: &str) -> i32 {
    answer_with(Arc::new(MockFiles::default()), host, data, body)
}

fn answer_with(files: Arc<dyn Files>, host: &mut MockHost, data: &str, body: &str) -> i32 {
    let mut game = sandbox(&format!(
        r#"{data} (func (export "fio_start") (i32.store (i32.const 60000) {body}))
        (func (export "fio_save") (result i64) (i64.const {}))"#,
        60_000i64 << 32 | 4
    ))
    .with_files(files);
    game.start(host);
    assert_eq!(game.take_fault(), None, "{body}");
    i32::from_le_bytes(game.save().try_into().unwrap())
}

/// `$object` of the first monster, whose UUID is at 0.
const FIRST: &str = "(call $object (i32.const 0) (i32.const 36))";

fn first() -> String {
    r#"(data (i32.const 0) "00000000-0000-4000-8000-000000000000")"#.to_owned()
}

#[test]
fn what_cannot_be_is_a_plain_no() {
    let mut host = MockHost::with_monsters(1);
    let bad_text = format!(
        r#"{} (data (i32.const 200) "\ff\fe") (data (i32.const 210) "a\0ab")"#,
        first()
    );
    let mut no = |expected: i32, body: String| {
        assert_eq!(answer(&mut host, &bad_text, &body), expected, "{body}");
        assert!(host.calls.is_empty(), "{body}: {:?}", host.calls);
    };
    let long = "(i32.const 1000) (i32.const 5000)";
    for who in [
        "(i32.const 0)",
        "(i32.const 77)",
        "(i32.const -1)",
        "(i32.const -2147483648)",
    ] {
        no(0, format!("(call $position {who} (i32.const 0))"));
        no(
            -1,
            format!("(call $name {who} (i32.const 0) (i32.const 64))"),
        );
        no(
            0,
            format!("(call $walk {who} (f64.const 1) (f64.const 1) (f64.const 1))"),
        );
        no(
            -1,
            format!(
                "(call $property {who} (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 64))"
            ),
        );
        no(0, format!("(call $set_property {who} (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 1))"));
    }
    no(
        0,
        "(call $listen (i32.const 77) (i32.const 0) (i32.const 1))".into(),
    );
    no(0, format!("(call $command {long})"));
    no(0, format!("(call $log {long})"));
    no(0, format!("(call $object {long})"));
    no(0, format!("(call $listen (i32.const 0) {long})"));
    no(
        0,
        format!("(call $set_property {FIRST} {long} (i32.const 0) (i32.const 1))"),
    );
    no(
        0,
        format!("(call $set_property {FIRST} (i32.const 0) (i32.const 1) {long})"),
    );
    no(
        0,
        format!("(call $input {FIRST} {long} (i32.const 0) (i32.const 1))"),
    );
    no(0, "(call $log (i32.const 200) (i32.const 2))".into());
    no(0, "(call $command (i32.const 200) (i32.const 2))".into());
    // Two console lines in one.
    no(0, "(call $command (i32.const 210) (i32.const 3))".into());
}

#[test]
fn numbers_that_are_not_finite_do_not_reach_fio() {
    let mut host = MockHost::with_monsters(1);
    host.ray = Some(RayHit {
        at: [f64::NAN, 1.0, 2.0],
        distance: f64::INFINITY,
        what: String::new(),
    });
    for bad in ["nan", "-nan", "nan:0x4000000000001", "inf", "-inf", "1e7"] {
        for walk in [
            "(f64.const B) (f64.const 1) (f64.const 1)",
            "(f64.const 1) (f64.const B) (f64.const 1)",
            "(f64.const 1) (f64.const 1) (f64.const B)",
        ] {
            let walk = walk.replace('B', bad);
            assert_eq!(
                answer(&mut host, &first(), &format!("(call $walk {FIRST} {walk})")),
                0
            );
        }
        for place in 0..6 {
            let body = format!("(block (result i32) (f64.store (i32.const {}) (f64.const {bad})) (call $ray (i32.const 304) (i32.const 0) (i32.const 400)))", 304 + place * 8);
            assert_eq!(answer(&mut host, "", &body), 0);
        }
    }
    let set = |value: &str| {
        format!("(call $set_property {FIRST} (i32.const 0) (i32.const 1) (i32.const 300) (i32.const {}))", value.len())
    };
    for bad in [
        "NaN",
        "inf",
        "-infinity",
        "1e999",
        "1, 2, nan",
        "0 inf 0",
        "0;nan",
        "[1.0,-inf]",
    ] {
        let data = format!(r#"{} (data (i32.const 300) "{bad}")"#, first());
        assert_eq!(answer(&mut host, &data, &set(bad)), 0, "{bad}");
    }
    assert!(host.calls.is_empty(), "{:?}", host.calls);
    // Words are words, and what Fio answers is made finite.
    let data = format!(r#"{} (data (i32.const 300) "to infinity")"#, first());
    assert_eq!(answer(&mut host, &data, &set("to infinity")), 1);
    let ray = "(block (result i32) (drop (call $ray (i32.const 304) (i32.const 0) (i32.const 400)))
        (i32.and (f64.eq (f64.load (i32.const 400)) (f64.const 0)) (f64.eq (f64.load (i32.const 424)) (f64.const 0))))";
    assert_eq!(answer(&mut host, "", ray), 1);
    host.objects[0].position[1] = f64::NAN;
    assert_eq!(
        answer(
            &mut host,
            &first(),
            &format!("(call $position {FIRST} (i32.const 400))")
        ),
        0
    );
}

const HIT: &str = r#"(func (export "fio_before_hit")
    (param $victim i32) (param $attacker i32) (param $kind i32) (param $weapon i32) (param $len i32)
    (param $damage f64) (param $health f64) (param $x f64) (param $y f64) (param $z f64) (result f64)"#;

#[test]
fn a_hits_answer_is_a_sensible_number() {
    let answers = |body: &str, damage: f64| {
        let mut game = sandbox(&format!("{HIT} {body})"));
        assert!(game.minds_hits());
        let answer = game.before_hit(&hit(damage));
        assert!(game.running(), "{:?}", game.take_fault());
        answer
    };
    assert_eq!(
        answers("(f64.mul (local.get $damage) (f64.const 2))", 5.0),
        10.0
    );
    assert_eq!(answers("(f64.const -3)", 5.0), -3.0);
    for bad in ["nan", "inf", "-inf"] {
        assert_eq!(answers(&format!("(f64.const {bad})"), 5.0), 5.0);
    }
    assert_eq!(answers("(f64.const 1e300)", 5.0), limits::NUMBER);
    assert_eq!(answers("(f64.const -1e300)", 5.0), -limits::NUMBER);
    assert_eq!(answers("(local.get $damage)", f64::NAN), 0.0);
    // Kind, weapon and place: 2 is melee, and "club" begins with 99.
    let all = "(f64.add (f64.convert_i32_u (i32.add (local.get $kind) (i32.load8_u (local.get $weapon))))
        (f64.add (local.get $z) (f64.convert_i32_u (i32.add (local.get $len) (local.get $attacker)))))";
    assert_eq!(answers(all, 1.0), 2.0 + 99.0 + 3.0 + 4.0);
    let mut none = sandbox("");
    assert!(!none.minds_hits());
    assert_eq!(none.before_hit(&hit(9.0)), 9.0);
}

const NO_WORLD: [&str; 18] = [
        "$find (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 0)",
        "$position (i32.const 1) (i32.const 0)",
        "$positions (i32.const 0) (i32.const 0) (i32.const 0)",
        "$property (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 0)",
        "$set_property (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 0)",
        "$value (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 0)",
        "$input (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 0)",
        "$command (i32.const 0) (i32.const 0)",
        "$walk (i32.const 1) (f64.const 0) (f64.const 0) (f64.const 0)",
        "$ray (i32.const 0) (i32.const 0) (i32.const 0)",
        "$listen (i32.const 0) (i32.const 0) (i32.const 0)",
        "$log (i32.const 0) (i32.const 0)",
        "$data_names (i32.const 0) (i32.const 0) (i32.const 0)",
        "$near (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 1) (f64.const 1) (i32.const 1) (i32.const 1) (i32.const 0) (i32.const 1)",
        "$data_size (i32.const 0) (i32.const 1)",
        "$data_read (i32.const 0) (i32.const 1) (i32.const 0) (i32.const 0) (i32.const 8)",
        "$helpers (i32.const 1)",
        "$give (i32.const 0) (i32.const 0) (i32.const 1)",
];

/// With no world to ask, a call says so and does nothing.
#[test]
fn no_world_is_not_a_fault() {
    let calls = NO_WORLD;
    for call in calls {
        let mut game = sandbox(&format!(
            r#"{HIT} (f64.convert_i32_s (call {call}))) (func (export "fio_save") (result i64)
                (i32.store (i32.const 0) (call {call})) (i64.const 4))"#
        ));
        // Even right after a call that had one.
        game.tick(&mut MockHost::default(), 0.016);
        assert_eq!(game.before_hit(&hit(1.0)), -2.0, "{call}");
        assert_eq!(game.save(), (-2i32).to_le_bytes(), "{call}");
        assert!(game.running());
    }
    for call in ["$random", "$time"] {
        assert_eq!(
            sandbox(&format!("{HIT} (call {call}))")).before_hit(&hit(1.0)),
            -1.0
        );
    }
}

// --- What works ---

#[test]
fn text_longer_than_its_room_is_had_by_asking_again() {
    let mut host = MockHost::with_monsters(1);
    host.objects[0]
        .properties
        .insert("0".into(), "é".repeat(50_000));
    let data = first();
    let ask = |room: i32| {
        format!("(call $property {FIRST} (i32.const 0) (i32.const 1) (i32.const 100) (i32.const {room}))")
    };
    // Cut at a whole letter, below the limit.
    assert_eq!(answer(&mut host, &data, &ask(10)), 65_536);
    host.objects[0]
        .properties
        .insert("0".into(), "five5".into());
    assert_eq!(answer(&mut host, &data, &ask(5)), 5);
    let twice = format!(
        "(block (result i32) (drop {}) (drop (call $answer (i32.const 100) (i32.const 1))) (drop (call $answer (i32.const 100) (i32.const 5))) (i32.load (i32.const 100)))",
        ask(4)
    );
    assert_eq!(
        answer(&mut host, &data, &twice),
        i32::from_le_bytes(*b"five")
    );
}

#[test]
fn many_places_are_read_at_once() {
    let mut host = MockHost::with_monsters(3);
    let body = |rest: &str| {
        format!(
            r#"(block (result i32)
            (drop (call $find (i32.const 40) (i32.const 7) (i32.const 100) (i32.const 3)))
            (i32.store (i32.const 104) (i32.const 999))
            (drop (call $positions (i32.const 100) (i32.const 3) (i32.const 200))) {rest})"#
        )
    };
    let data = r#"(data (i32.const 40) "monster")"#;
    assert_eq!(
        answer(
            &mut host,
            data,
            &body("(i32.trunc_f64_s (f64.load (i32.const 248)))")
        ),
        20
    );
    // The one that is not there: this NaN and no other.
    assert_eq!(
        answer(
            &mut host,
            data,
            &body("(i64.eq (i64.load (i32.const 224)) (i64.const 0x7ff8000000000000))")
        ),
        1
    );
    assert_eq!(
        answer(
            &mut host,
            data,
            &body("(call $positions (i32.const 100) (i32.const 3) (i32.const 200))")
        ),
        2
    );
}

#[test]
fn an_event_and_a_state_arrive_whole() {
    // Kept as they come: the numbers, then the text.
    let mut game = sandbox(
        r#"(func (export "fio_event") (param i32 i32 i32 i32 i32 i32)
            (i32.store (i32.const 0) (local.get 0)) (i32.store (i32.const 4) (local.get 1))
            (i32.store (i32.const 8) (local.get 2)) (i32.store (i32.const 12) (local.get 4))
            (i32.store (i32.const 16) (local.get 5))
            (memory.copy (i32.const 20) (local.get 3) (i32.add (local.get 4) (local.get 5))))
        (func (export "fio_load") (param i32 i32) (memory.copy (i32.const 0) (local.get 0) (local.get 1)))
        (func (export "fio_save") (result i64) (i64.const 32))"#,
    );
    let mut host = MockHost::default();
    let event = Event::Output {
        source: "a-uuid".into(),
        output: "OnUse".into(),
        value: "7".into(),
        activator: "!player".into(),
    };
    game.event(&mut host, &event);
    let mut kept: Vec<u8> = [1i32, 1, 2, 5, 1]
        .iter()
        .flat_map(|n| n.to_le_bytes())
        .collect();
    kept.extend(b"OnUse7");
    kept.resize(32, 0);
    assert_eq!(game.save(), kept);
    game.event(
        &mut host,
        &Event::Key {
            player: "!player".into(),
            key: "G".into(),
            down: false,
        },
    );
    assert_eq!(
        game.save()[..12],
        [3i32, 2, 0].map(i32::to_le_bytes).concat()
    );
    game.load(&mut host, &kept);
    assert_eq!(game.save(), kept);
}

/// Something of everything, for the tests that only want a module at work.
const BUSY: &str = r#"
    (data (i32.const 0) "monsterhealthOnDeath")
    (table 2 funcref) (elem (i32.const 0) $more $less) (type $step (func (param f64) (result f64)))
    (global $sum (mut f64) (f64.const 1))
    (func $more (param f64) (result f64) (f64.add (local.get 0) (call $random)))
    (func $less (param f64) (result f64) (f64.div (local.get 0) (f64.const 3)))
    (func (export "fio_start") (drop (call $listen (i32.const 0) (i32.const 13) (i32.const 7))))
    (func (export "fio_tick") (param $dt f64) (local $n i32) (local $i i32) (local $at i32)
        (local.set $n (call $find (i32.const 0) (i32.const 7) (i32.const 2000) (i32.const 1000)))
        (drop (call $positions (i32.const 2000) (local.get $n) (i32.const 8000)))
        (block $done (loop $each
            (br_if $done (i32.ge_u (local.get $i) (local.get $n)))
            (local.set $at (i32.add (i32.const 8000) (i32.mul (local.get $i) (i32.const 24))))
            (global.set $sum (call_indirect (type $step)
                (f64.add (global.get $sum) (f64.sqrt (f64.load (local.get $at))))
                (i32.and (local.get $i) (i32.const 1))))
            (drop (call $walk (i32.load (i32.add (i32.const 2000) (i32.mul (local.get $i) (i32.const 4))))
                (f64.sub (f64.const 1) (local.get $dt)) (f64.const 1) (global.get $sum)))
            (local.set $i (i32.add (local.get $i) (i32.const 1))) (br $each))))
    (func (export "fio_event") (param i32 i32 i32 i32 i32 i32) (global.set $sum (f64.add (global.get $sum) (f64.const 1))))
    (func (export "fio_save") (result i64) (f64.store (i32.const 100) (global.get $sum)) (i64.const 429496729608))
    (func (export "fio_load") (param i32 i32) (global.set $sum (f64.load (local.get 0))))
    (func (export "fio_before_hit") (param i32 i32 i32 i32 i32 f64 f64 f64 f64 f64) (result f64)
        (f64.add (local.get 5) (global.get $sum)))"#;

fn played(game: &mut Sandbox) -> (MockHost, Vec<u8>, u64) {
    let mut host = MockHost::with_monsters(20);
    game.start(&mut host);
    for _ in 0..50 {
        game.event(&mut host, &key("w"));
        game.tick(&mut host, 1.0 / 60.0);
    }
    let damage = game.before_hit(&hit(1.0));
    assert_eq!(game.take_fault(), None);
    (host, game.save(), damage.to_bits())
}

#[test]
fn the_same_twice_and_afresh() {
    let wasm = module(BUSY);
    let mut first = Sandbox::new(&wasm).unwrap();
    let mut fresh = first.fresh().unwrap();
    let was = played(&mut first);
    assert!(was.0.calls.len() > 900);
    assert_eq!(played(&mut fresh), was);
    assert_eq!(played(&mut Sandbox::new(&wasm).unwrap()), was);
    // Asked of one that has played, it still begins at the beginning, and
    // the two do not meet.
    let mut again = first.fresh().unwrap();
    let kept = first.save();
    assert_eq!(played(&mut again), was);
    assert_eq!(first.save(), kept);
    // A state given back gives the state.
    let mut other = first.fresh().unwrap();
    other.load(&mut MockHost::default(), &was.1);
    assert_eq!(other.save(), was.1);
}

#[test]
fn a_stopped_game_can_be_made_afresh() {
    let mut game = sandbox(
        r#"(func (export "fio_start") (i32.store (i32.const 0) (i32.const 1)) unreachable)
        (func (export "fio_save") (result i64) (i64.const 4))"#,
    );
    game.start(&mut MockHost::default());
    let mut fresh = game.fresh().unwrap();
    stopped(&mut game, "gave up");
    assert!(fresh.running());
    assert_eq!(fresh.save(), [0; 4], "a memory of its own");
}

/// Every operation that can make a NaN makes the same one, whatever the
/// machine: an x86's own would have the sign bit set.
#[test]
fn a_nan_has_one_set_of_bits() {
    let odd = "(f64.const -nan:0x4000000000123)";
    let zero = "(f64.const 0)";
    let inf = "(f64.const inf)";
    let mut made = vec![
        format!("(f64.div {zero} {zero})"),
        format!("(f64.sub {inf} {inf})"),
        format!("(f64.mul {zero} {inf})"),
        "(f64.sqrt (f64.const -1))".to_owned(),
        "(f64.promote_f32 (f32.const -nan:0x200001))".to_owned(),
        "(f64.promote_f32 (f32.div (f32.const 0) (f32.const 0)))".to_owned(),
    ];
    for one in ["sqrt", "ceil", "floor", "trunc", "nearest"] {
        made.push(format!("(f64.{one} {odd})"));
        made.push(format!(
            "(f64.promote_f32 (f32.{one} (f32.const -nan:0x200001)))"
        ));
    }
    for two in ["add", "sub", "mul", "div", "min", "max"] {
        made.push(format!("(f64.{two} {odd} (f64.const 1))"));
        made.push(format!("(f64.{two} (f64.const 1) {odd})"));
        made.push(format!("(f64.{two} {odd} {odd})"));
    }
    for made in made {
        // Through a variable as well, so that nothing is worked out beforehand.
        let body = format!("(i64.eq (i64.reinterpret_f64 {made}) (i64.const 0x7ff8000000000000))");
        assert_eq!(answer(&mut MockHost::default(), "", &body), 1, "{made}");
        let body = body.replace(odd, "(f64.load (i32.const 8))");
        let data = r#"(data (i32.const 8) "\23\01\00\00\00\00\f4\ff")"#;
        assert_eq!(answer(&mut MockHost::default(), data, &body), 1, "{made}");
    }
    for made in [
        "(f32.demote_f64 (f64.load (i32.const 8)))",
        "(f32.div (f32.load (i32.const 0)) (f32.const 0))",
    ] {
        let body = format!("(i32.eq (i32.reinterpret_f32 {made}) (i32.const 0x7fc00000))");
        let data = r#"(data (i32.const 8) "\23\01\00\00\00\00\f4\ff")"#;
        assert_eq!(answer(&mut MockHost::default(), data, &body), 1, "{made}");
    }
}

/// A fault of Fio's own, met while it answers, is not hidden as the game's.
#[test]
fn fios_own_panic_is_not_the_games() {
    struct Broken(MockHost);
    #[rustfmt::skip]
    impl Host for Broken {
        fn find(&mut self, kind: &str) -> Vec<String> { self.0.find(kind) }
        fn count(&mut self, kind: &str) -> usize { self.0.count(kind) }
        fn position(&mut self, who: &str) -> Option<[f64; 3]> { self.0.position(who) }
        fn property(&mut self, who: &str, key: &str) -> Option<String> { self.0.property(who, key) }
        fn set_property(&mut self, who: &str, key: &str, value: &str) -> bool { self.0.set_property(who, key, value) }
        fn value(&mut self, who: &str, key: &str) -> Option<String> { self.0.value(who, key) }
        fn input(&mut self, who: &str, input: &str, parameter: &str) -> bool { self.0.input(who, input, parameter) }
        fn command(&mut self, line: &str) -> bool { self.0.command(line) }
        fn walk(&mut self, who: &str, x: f64, z: f64, speed: f64) -> bool { self.0.walk(who, x, z, speed) }
        fn ray(&mut self, from: [f64; 3], to: [f64; 3], ignore: &str) -> Option<RayHit> { self.0.ray(from, to, ignore) }
        fn near(&mut self, from: &[String], to: &[String], radius: f64, most: u32, sight: bool) -> NearAnswer { self.0.near(from, to, radius, most, sight) }
        fn listen(&mut self, who: &str, output: &str) { self.0.listen(who, output) }
        fn log(&mut self, _: &str) { panic!("Fio's own") }
        fn random(&mut self) -> f64 { self.0.random() }
        fn time(&mut self) -> f64 { self.0.time() }
        fn remembered(&mut self) -> String { self.0.remembered() }
        fn remember(&mut self, text: &str) { self.0.remember(text) }
    }
    let mut game =
        sandbox(r#"(func (export "fio_start") (drop (call $log (i32.const 0) (i32.const 0))))"#);
    let panic = catch_unwind(AssertUnwindSafe(|| {
        game.start(&mut Broken(MockHost::default()))
    }))
    .unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"Fio's own"));
}

/// Modules with a few bytes changed: whatever is still taken is played, and
/// nothing may panic, hang, or end other than running or stopped with a
/// reason. The seed is fixed, so a failure is one that can be met again.
#[test]
fn changed_modules_do_no_harm() {
    fuzz(&module(BUSY), 1_500, 0x9e37_79b9_7f4a_7c15);
}

/// The same for as long as is wanted: `FIO_FUZZ=1000000`.
#[test]
#[ignore = "as long as is wanted"]
fn changed_modules_do_no_harm_for_long() {
    let rounds = std::env::var("FIO_FUZZ")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(100_000);
    fuzz(&module(BUSY), rounds, 0xd1b5_4a32_d192_ed03);
}

fn fuzz(whole: &[u8], rounds: u32, mut seed: u64) {
    let mut next = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 33) as usize % below
    };
    // Where the functions' own bytes are: most changes elsewhere are refused.
    let code = whole.len() * 2 / 3;
    let (mut taken, mut ended) = (0, 0);
    for round in 0..rounds {
        let mut wasm = whole.to_vec();
        for _ in 0..1 + next(3) {
            let at = if next(4) == 0 {
                next(wasm.len())
            } else {
                code + next(wasm.len() - code)
            };
            match next(8) {
                0 => drop(wasm.remove(at)),
                1 => wasm.insert(at, next(256) as u8),
                2 => wasm[at] = [0, 1, 0x7f, 0x80, 0xff, 0x0b, 0x40][next(7)],
                3 => wasm[at] = wasm[at].wrapping_add(1),
                _ => wasm[at] ^= 1 << next(8),
            }
        }
        let Ok(mut game) = Sandbox::new(&wasm) else {
            continue;
        };
        taken += 1;
        let mut host = MockHost::with_monsters(3);
        game.start(&mut host);
        for _ in 0..2 {
            game.event(&mut host, &key("w"));
            game.tick(&mut host, 0.016);
        }
        let damage = game.before_hit(&hit(1.0));
        let kept = game.save();
        game.load(&mut host, &kept);
        assert!(damage.is_finite() && kept.len() <= limits::SAVED_BYTES);
        let fault = game.take_fault();
        assert_eq!(game.running(), fault.is_none(), "round {round}");
        let fault = fault.unwrap_or_default();
        assert!(!fault.contains("broke the interpreter"), "round {round}");
        ended += u32::from(!fault.is_empty());
    }
    println!("{rounds} modules: {taken} taken, {ended} of them stopped");
    assert!(
        taken > rounds / 50,
        "the changes are too rough to test anything: {taken} taken"
    );
}

/// Every import with arguments of every sort, by chance from a fixed seed:
/// it goes on, or it stops for a reason that is its own.
#[test]
fn calls_with_any_arguments_do_no_harm() {
    const WHOLE: [&str; 14] = [
        "0",
        "1",
        "2",
        "3",
        "8",
        "36",
        "255",
        "4096",
        "4097",
        "65500",
        "65536",
        "-1",
        "2147483647",
        "-2147483648",
    ];
    const NUMBERS: [&str; 8] = ["0", "-1", "0.5", "1e6", "1e300", "nan", "-inf", "5e-324"];
    let mut seed = 0x6a09_e667u32;
    let mut next = |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as usize % below
    };
    let imports: Vec<(&str, Vec<&str>)> = IMPORTS
        .lines()
        .filter_map(|line| line.split_once("(func $"))
        .map(|(_, rest)| {
            let name = rest.split([' ', ')']).next().unwrap();
            let types = rest
                .split_once("(param ")
                .map_or("", |(_, p)| p.split(')').next().unwrap());
            (name, types.split_whitespace().collect())
        })
        .collect();
    assert_eq!(imports.len(), calls::NAMES.len());
    let (mut stopped, mut went_on) = (0, 0);
    for _ in 0..400 {
        let mut body = String::new();
        for _ in 0..3 {
            let (name, types) = &imports[next(imports.len())];
            body += &format!("(drop (call ${name}");
            for ty in types {
                let from = if *ty == "i32" {
                    &WHOLE[..]
                } else {
                    &NUMBERS[..]
                };
                body += &format!(" ({ty}.const {})", from[next(from.len())]);
            }
            body += "))";
        }
        let mut game = sandbox(&format!(
            r#"{} (func (export "fio_start") {body}) (func (export "fio_save") (result i64) {body} (i64.const 0))"#,
            first()
        ));
        let mut host = MockHost::with_monsters(3);
        game.start(&mut host);
        game.save();
        match game.take_fault() {
            Some(fault) => {
                assert!(fault.contains("outside its memory"), "{fault}: {body}");
                stopped += 1;
            }
            None => went_on += 1,
        }
        for call in &host.calls {
            assert!(!call.contains("NaN") && !call.contains("inf"), "{call}");
        }
    }
    assert!(stopped > 20 && went_on > 5, "{stopped} {went_on}");
}

// --- Helpers ---

/// Four helpers have two jobs each from every tick, and one from every
/// event; all of a job's text comes back in its answer. The first helper is
/// slow. Lines: `-T` for tick T, `HTjH` for an answer.
const HELPED: &str = r#"
    (global $t (mut i32) (i32.const 65))
    (func $ask (param $h i32) (param $job i32)
        (i32.store8 (i32.const 600) (i32.add (local.get $h) (i32.const 48)))
        (i32.store8 (i32.const 601) (global.get $t))
        (i32.store8 (i32.const 602) (local.get $job))
        (drop (call $give (local.get $h) (i32.const 600) (i32.const 3))))
    (func (export "fio_start") (drop (call $helpers (i32.const 4))))
    (func (export "fio_tick") (param f64) (local $h i32)
        (i32.store8 (i32.const 512) (i32.const 45))
        (i32.store8 (i32.const 513) (global.get $t))
        (drop (call $log (i32.const 512) (i32.const 2)))
        (local.set $h (i32.const 3))
        (loop $l
            (call $ask (local.get $h) (i32.const 97))
            (call $ask (local.get $h) (i32.const 98))
            (br_if $l (i32.ge_s (local.tee $h (i32.sub (local.get $h) (i32.const 1))) (i32.const 0))))
        (global.set $t (i32.add (global.get $t) (i32.const 1))))
    (func (export "fio_event") (param i32 i32 i32 i32 i32 i32) (call $ask (i32.const 1) (i32.const 101)))
    (func (export "fio_save") (result i64) (i32.store8 (i32.const 0) (global.get $t)) (i64.const 1))
    (func (export "fio_load") (param i32 i32) (global.set $t (i32.load8_u (local.get 0)))
        (drop (call $helpers (i32.const 4))))
    (func (export "fio_help") (param $at i32) (param $len i32) (result i64) (local $i i32)
        (if (i32.eq (i32.load8_u (local.get $at)) (i32.const 48))
            (then (loop $l (br_if $l (i32.lt_u
                (local.tee $i (i32.add (local.get $i) (i32.const 1))) (i32.const 30000))))))
        (i64.or (i64.shl (i64.extend_i32_u (local.get $at)) (i64.const 32)) (i64.extend_i32_u (local.get $len))))
    (func (export "fio_helped") (param $h i32) (param $at i32) (param $len i32)
        (i32.store8 (i32.add (local.get $at) (local.get $len)) (i32.add (local.get $h) (i32.const 48)))
        (drop (call $log (local.get $at) (i32.add (local.get $len) (i32.const 1)))))"#;

/// As on a machine of so many cores.
fn on(cores: usize, mut game: Sandbox) -> Sandbox {
    game.cores = cores;
    game
}

/// A game that starts `count` helpers and in each tick gives a job of 4
/// bytes, its number, to each; `help` is the body of `fio_help`.
fn helped_by(count: u32, help: &str) -> Sandbox {
    sandbox(&format!(
        r#"(func (export "fio_start") (drop (call $helpers (i32.const {count}))))
        (func (export "fio_tick") (param f64) (local $h i32)
            (loop $l (i32.store (i32.const 0) (local.get $h))
                (drop (call $give (local.get $h) (i32.const 0) (i32.const 4)))
                (br_if $l (i32.lt_u (local.tee $h (i32.add (local.get $h) (i32.const 1))) (i32.const {count})))))
        (func (export "fio_help") (param i32 i32) (result i64) {help})"#
    ))
}

const CORES: [usize; 4] = [1, 2, 3, 16];

#[test]
fn answers_come_one_tick_later_in_order_whatever_the_cores() {
    for cores in CORES {
        let mut game = on(cores, sandbox(HELPED));
        let mut host = MockHost::default();
        game.start(&mut host);
        let mut lines = Vec::new();
        for tick in 'A'..='J' {
            game.tick(&mut host, 0.016);
            if let Some(last) = (tick > 'A').then(|| (tick as u8 - 1) as char) {
                for h in 0..4 {
                    lines.extend(["a", "b"].map(|job| format!("{h}{last}{job}{h}")));
                }
            }
            lines.push(format!("-{tick}"));
            assert_eq!(host.log, lines, "{cores} cores");
        }
        assert_eq!(game.take_fault(), None);
        assert_eq!(game.save()[..1], *b"K");
    }
}

/// Play on from `state`, or from the start, and what was logged.
fn played_on(game: &mut Sandbox, host: &mut MockHost) {
    for _ in 0..3 {
        game.event(host, &key("w"));
        game.tick(host, 0.016);
    }
    game.event(host, &key("w"));
}

#[test]
fn a_game_saved_with_its_helpers_at_work_goes_on_as_if_not() {
    for cores in CORES {
        let mut game = on(cores, sandbox(HELPED));
        let mut host = MockHost::default();
        game.start(&mut host);
        played_on(&mut game, &mut host);
        let state = game.save();
        assert_eq!(game.save(), state);
        host.log.clear();
        let mut later = MockHost::default();
        let mut other = on(5 - cores.min(4), game.fresh().unwrap());
        other.load(&mut later, &state);
        assert_eq!(other.save(), state, "nothing is lost in between");
        played_on(&mut game, &mut host);
        played_on(&mut other, &mut later);
        assert_eq!(host.log[2], "1Ce1", "a job of an event before the save");
        assert_eq!(later, host);
        assert_eq!(other.save(), game.save());
        assert_eq!(game.take_fault().or(other.take_fault()), None);
    }
}

#[test]
fn a_game_with_other_helpers_drops_what_waited() {
    let mut game = sandbox(HELPED);
    let mut host = MockHost::default();
    game.start(&mut host);
    game.tick(&mut host, 0.016);
    let state = game.save();
    for count in [0, 3, 5] {
        let text = HELPED.replace(
            "$helpers (i32.const 4)",
            &format!("$helpers (i32.const {count})"),
        );
        let mut other = sandbox(&text);
        let mut host = MockHost::default();
        other.load(&mut host, &state);
        assert_eq!(host.log.len(), 1);
        assert!(host.log[0].contains("other helpers"));
        other.tick(&mut host, 0.016);
        assert_eq!(host.log[1..], ["-B"]);
        assert!(other.running());
    }
}

#[test]
fn a_damaged_saved_game_is_refused_and_no_more() {
    let mut game = sandbox(HELPED);
    let mut host = MockHost::default();
    game.start(&mut host);
    game.tick(&mut host, 0.016);
    game.event(&mut host, &key("w"));
    let state = game.save();
    let mut tried = Vec::new();
    for at in 0..state.len() {
        tried.push(state[..at].to_vec());
        tried.push(state[at..].to_vec());
        for with in [0, 1, 0x7f, 0x80, 0xff, state[at] ^ 1] {
            let mut other = state.clone();
            other[at] = with;
            tried.push(other);
        }
    }
    let mut refused = 0;
    for state in tried {
        // Never more than was there.
        let read = helpers::Pending::read(&state);
        if let Ok((own, waiting)) = &read {
            let all = waiting.answers.iter().chain(&waiting.jobs);
            assert!(own.len() + all.map(|m| m.bytes.len()).sum::<usize>() <= state.len());
        }
        let mut other = game.fresh().unwrap();
        let mut host = MockHost::default();
        other.load(&mut host, &state);
        assert_eq!(other.running(), read.is_ok());
        if read.is_err() {
            refused += 1;
            stopped(
                &mut other,
                "stopped in its load: what was kept of its helpers is damaged",
            );
        } else {
            other.tick(&mut host, 0.016);
            other.tick(&mut host, 0.016);
            assert_eq!(other.take_fault(), None);
        }
    }
    assert!(refused > 100, "{refused}");
}

/// Whatever a game keeps comes back as it was, also what looks like Fio's.
#[test]
fn a_games_own_bytes_are_never_taken_for_what_waited() {
    use helpers::{Message, Pending};
    let mut waited = b"mine".to_vec();
    let one = Message {
        helper: 1,
        bytes: b"job".to_vec(),
    };
    Pending::write(2, &[], std::slice::from_ref(&one), &mut waited);
    for own in [&waited[..], &waited[waited.len() - 16..], b"", b"plain"] {
        let mut kept = own.to_vec();
        Pending::write(0, &[], &[], &mut kept);
        assert_eq!(Pending::read(&kept), Ok((own, Pending::default())));
        let mut kept = own.to_vec();
        Pending::write(2, &[], std::slice::from_ref(&one), &mut kept);
        let (back, waiting) = Pending::read(&kept).unwrap();
        assert_eq!((back, &waiting.jobs[0]), (own, &one));
    }
    // The most there can be is let through, and one more is not.
    let full = |n: usize| -> Vec<Message> {
        let size = limits::HELPER_BYTES / limits::MESSAGES;
        let first = limits::HELPER_BYTES - size * (limits::MESSAGES - 1);
        let of = |i| Message {
            helper: 7,
            bytes: vec![1; if i == 0 { first } else { size }],
        };
        (0..n).map(of).collect()
    };
    let mut kept = vec![2; limits::STATE_BYTES];
    let most = full(limits::MESSAGES);
    Pending::write(8, &most, &most, &mut kept);
    assert_eq!(kept.len(), limits::SAVED_BYTES);
    let (own, waiting) = Pending::read(&kept).unwrap();
    assert_eq!(own.len(), limits::STATE_BYTES);
    assert!(waiting.answers == most && waiting.jobs == most);
    let mut kept = Vec::new();
    Pending::write(8, &full(limits::MESSAGES + 1), &[], &mut kept);
    assert!(Pending::read(&kept).is_err());
}

#[test]
fn a_game_without_helpers_has_nothing_of_them() {
    let mut game = sandbox(BUSY);
    let (_, state, _) = played(&mut game);
    assert!(game.helpers.is_none());
    assert_eq!(state.len(), 8, "only its own bytes");
    // Nor one that could, and asks for none.
    let mut game = helped_by(0, "(i64.const 0)");
    let mut host = MockHost::default();
    game.start(&mut host);
    game.tick(&mut host, 0.016);
    assert!(game.helpers.is_none() && game.running());
    assert_eq!(game.save(), b"");
}

/// Stops with `why`, the same on one core and on many.
fn helper_stops(count: u32, help: &str, why: &str) {
    for cores in CORES {
        let mut game = on(cores, helped_by(count, help));
        let mut host = MockHost::default();
        game.start(&mut host);
        game.tick(&mut host, 0.016);
        assert!(game.running(), "not known before the next tick");
        game.tick(&mut host, 0.016);
        stopped(&mut game, why);
    }
}

#[test]
fn a_helper_that_fails_stops_the_game() {
    let only = |n: i32, what: &str| {
        format!(
            "(if (i32.eq (i32.load (local.get 0)) (i32.const {n})) (then {what})) (i64.const 0)"
        )
    };
    helper_stops(
        4,
        &only(2, "(loop $l (br $l))"),
        "stopped in its helper 2: it did more work than it may",
    );
    helper_stops(
        8,
        &only(7, "unreachable"),
        "stopped in its helper 7: it gave up",
    );
    helper_stops(
        1,
        "(i64.const -1)",
        "helper 0: it gave Fio an address outside its memory",
    );
    // Two at once: always the first, however slow it is to fail.
    let two = "(if (i32.eqz (i32.load (local.get 0))) (then (loop $l (br $l)))) unreachable";
    helper_stops(3, two, "helper 0: it did more work");
    // A game that saves is told as well.
    let mut game = helped_by(2, "unreachable");
    game.start(&mut MockHost::default());
    game.tick(&mut MockHost::default(), 0.016);
    assert_eq!(game.save(), b"");
    stopped(&mut game, "helper 0: it gave up");
}

#[test]
fn a_helper_has_less_memory_than_the_game() {
    // One page is there; 511 more are the 32 MB.
    let grow = |pages: u32| {
        format!("(if (i32.eq (memory.grow (i32.const {pages})) (i32.const -1)) (then unreachable)) (i64.const 0)")
    };
    helper_stops(2, &grow(512), "helper 0: it gave up");
    let mut game = helped_by(2, &grow(511));
    let mut host = MockHost::default();
    game.start(&mut host);
    game.tick(&mut host, 0.016);
    game.save();
    assert_eq!(game.take_fault(), None);
    // A module that begins with more cannot be a helper.
    let big = module_text(HELPED).replace("\"memory\") 1", "\"memory\") 513");
    let mut game = Sandbox::new(&wat::parse_str(big).unwrap()).unwrap();
    game.start(&mut host);
    stopped(&mut game, "helper 0");
}

#[test]
fn what_helpers_send_has_limits() {
    let answer = |bytes: usize| format!("(drop (memory.grow (i32.const 32))) (i64.const {bytes})");
    let one = limits::HELPER_BYTES;
    helper_stops(
        1,
        &answer(one + 1),
        "helper 0: it answered more than 1048576 bytes in a tick",
    );
    helper_stops(
        2,
        &answer(one / 2 + 1),
        "stopped in its helpers: together they answered more than",
    );
    let mut game = helped_by(2, &answer(one / 2));
    let mut host = MockHost::default();
    game.start(&mut host);
    game.tick(&mut host, 0.016);
    let kept = game.save().len();
    assert!(kept > one && kept <= limits::SAVED_BYTES, "{kept}");
    // Jobs: how many are taken, by size.
    for (size, taken) in [(0, 1_000), (100, 1_000), (60_000, 17), (50_000, 20)] {
        let mut game = sandbox(&format!(
            r#"(func (export "fio_start") (drop (call $helpers (i32.const 2))))
            (func (export "fio_help") (param i32 i32) (result i64) (i64.const 0))
            (func (export "fio_tick") (param f64) (local $i i32) (local $n i32)
                (loop $l (local.set $n (i32.add (local.get $n) (call $give (i32.const 1) (i32.const 0) (i32.const {size}))))
                    (br_if $l (i32.lt_u (local.tee $i (i32.add (local.get $i) (i32.const 1))) (i32.const 3000))))
                (i32.store (i32.const 0) (local.get $n)))
            (func (export "fio_save") (result i64) (i64.const 4))"#
        ));
        game.start(&mut host);
        // The same in each tick, and no more though all is given twice.
        for _ in 0..3 {
            game.tick(&mut host, 0.016);
            assert_eq!(game.save()[..4], i32::to_le_bytes(taken), "{size}");
        }
    }
}

#[test]
fn a_helper_can_ask_fio_nothing() {
    let more = [
        "$object (i32.const 0) (i32.const 1)",
        "$name (i32.const 1) (i32.const 0) (i32.const 8)",
        "$answer (i32.const 0) (i32.const 8)",
    ];
    for call in NO_WORLD.iter().chain(&more) {
        let mut game = helped_by(
            1,
            &format!("(i32.store (i32.const 0) (call {call})) (i64.const 4)"),
        )
        .with_files(files());
        let mut host = MockHost::with_monsters(2);
        game.start(&mut host);
        game.tick(&mut host, 0.016);
        game.wait();
        let answers = game.helpers.as_mut().unwrap().take_answers();
        assert_eq!(answers[0].bytes, (-2i32).to_le_bytes(), "{call}");
        assert_eq!(host, MockHost::with_monsters(2), "{call}");
    }
    for call in ["$random", "$time"] {
        let help = format!("(f64.store (i32.const 0) (call {call})) (i64.const 8)");
        let mut game = helped_by(1, &help);
        game.start(&mut MockHost::default());
        game.tick(&mut MockHost::default(), 0.016);
        game.wait();
        let answers = game.helpers.as_mut().unwrap().take_answers();
        assert_eq!(answers[0].bytes, (-1f64).to_le_bytes());
    }
}

/// Each has a memory of its own, which lasts: a counter in it goes up by one
/// a tick, and the game's stays as it was.
#[test]
fn a_helpers_memory_is_its_own() {
    let mut game = helped_by(
        3,
        "(i32.store (i32.const 9000) (i32.add (i32.load (i32.const 9000)) (i32.const 1)))
        (i64.const 38654705664004)",
    );
    let mut host = MockHost::default();
    game.start(&mut host);
    for tick in 1..5u32 {
        game.tick(&mut host, 0.016);
        game.wait();
        let answers = game.helpers.as_ref().unwrap().answers();
        assert_eq!(answers.len(), 3);
        assert!(answers.iter().all(|a| a.bytes == tick.to_le_bytes()));
        let machine = game.machine.as_ref().unwrap();
        assert_eq!(machine.packed((9000 << 32) | 4).unwrap(), [0; 4]);
    }
}

/// The work of a tick is shared out by how many there are, though the rest
/// have nothing to do.
#[test]
fn helpers_share_one_budget_evenly() {
    let work = |count: u32, steps: u64| {
        let mut game = sandbox(&format!(
            r#"(func (export "fio_start") (drop (call $helpers (i32.const {count}))))
            (func (export "fio_tick") (param f64) (drop (call $give (i32.const 0) (i32.const 0) (i32.const 0))))
            (func (export "fio_help") (param i32 i32) (result i64) (local $i i32)
                (loop $l (br_if $l (i32.lt_u (local.tee $i (i32.add (local.get $i) (i32.const 1))) (i32.const {steps}))))
                (i64.const 0))"#
        ));
        game.start(&mut MockHost::default());
        for _ in 0..3 {
            game.tick(&mut MockHost::default(), 0.016);
        }
        game.running()
    };
    // (A round of the loop is some 10 of fuel.)
    for count in [1, 2, 8] {
        let share = limits::FUEL_HELPERS / u64::from(count);
        assert!(work(count, share / 12), "{count}");
        assert!(!work(count, share), "{count}");
    }
}

#[test]
fn helpers_are_started_once_and_only_in_the_beginning() {
    // The answers of three calls, and in a tick of one more.
    let asked = |counts: [i32; 3], export: &str| {
        let call = |i: usize| {
            format!(
                "(i32.store8 (i32.const {i}) (call $helpers (i32.const {})))",
                counts[i]
            )
        };
        let mut game = sandbox(
            &format!(
                r#"(func (export "{export}") {} {} {})
            (func (export "fio_tick") (param f64)
                (i32.store8 (i32.const 3) (call $helpers (i32.const 1)))
                (i32.store8 (i32.const 4) (call $give (i32.const 2) (i32.const 0) (i32.const 1)))
                (i32.store8 (i32.const 5) (call $give (i32.const -1) (i32.const 0) (i32.const 1))))
            (func (export "fio_help") (param i32 i32) (result i64) (i64.const 0))
            (func (export "fio_save") (result i64) (i64.const 6))"#,
                call(0),
                call(1),
                call(2)
            )
            .replace(
                "(func (export \"fio_load\")",
                "(func (export \"fio_load\") (param i32 i32)",
            ),
        );
        let mut host = MockHost::default();
        if export == "fio_load" {
            game.load(&mut host, b"x")
        } else {
            game.start(&mut host)
        }
        game.tick(&mut host, 0.016);
        assert_eq!(game.take_fault(), None);
        game.save()[..6].to_vec()
    };
    for export in ["fio_start", "fio_load"] {
        assert_eq!(asked([2, 2, 1], export), [1, 0, 0, 0, 0, 0]);
        assert_eq!(asked([9, -1, 8], export), [0, 0, 1, 0, 1, 0]);
        assert_eq!(asked([0, 1, 1], export), [1, 0, 0, 0, 0, 0]);
    }
    // Without a function for them to run there are none; and none are given
    // jobs in a load.
    let mut game = sandbox(
        r#"(func (export "fio_start") (i32.store (i32.const 0) (call $helpers (i32.const 1))))
        (func (export "fio_save") (result i64) (i64.const 4))"#,
    );
    game.start(&mut MockHost::default());
    assert_eq!(game.save(), [0; 4]);
    let mut game = sandbox(
        r#"(func (export "fio_load") (param i32 i32) (drop (call $helpers (i32.const 1)))
            (i32.store (i32.const 0) (call $give (i32.const 0) (i32.const 0) (i32.const 0))))
        (func (export "fio_help") (param i32 i32) (result i64) (i64.const 0))
        (func (export "fio_save") (result i64) (i64.const 4))"#,
    );
    game.load(&mut MockHost::default(), b"x");
    assert_eq!(game.save(), [0; 4]);
}

/// However it ends, no thread is left, and it does not take long.
#[test]
fn no_thread_is_left_behind() {
    let work = "(local $i i32) (loop $l (br_if $l (i32.lt_u
        (local.tee $i (i32.add (local.get $i) (i32.const 1))) (i32.const 100000)))) (i64.const 0)";
    let ends: [fn(&mut Option<Sandbox>); 4] = [
        |game| *game = None,
        |game| game.as_mut().unwrap().stop("tick", "of a test"),
        |game| game.as_mut().unwrap().load(&mut MockHost::default(), b""),
        |game| game.as_mut().unwrap().start(&mut MockHost::default()),
    ];
    for end in ends {
        for cores in [2, 16] {
            let mut game = on(cores, helped_by(8, work));
            let mut host = MockHost::default();
            game.start(&mut host);
            game.tick(&mut host, 0.016);
            // Each thread holds one of these until it has ended.
            let threads = game.helpers.as_ref().unwrap().threads();
            assert_eq!(threads.strong_count(), 1 + (cores - 1).min(8));
            let begun = Instant::now();
            let mut game = Some(game);
            end(&mut game);
            assert_eq!(threads.strong_count(), 0);
            assert!(begun.elapsed() < Duration::from_secs(5));
        }
    }
}

#[test]
fn changed_modules_with_helpers_do_no_harm() {
    fuzz(&module(HELPED), 1_500, 0x2545_f491_4f6c_dd1d);
}

#[test]
#[ignore = "long"]
fn changed_modules_with_helpers_do_no_harm_for_long() {
    fuzz(&module(HELPED), 60_000, 0x9e37_79b9_7f4a_7c15);
}

/// `sdk/examples/crowd`, built and named in `FIO_CROWD`: what its helpers
/// take off a tick.
#[test]
#[ignore = "needs the example built"]
fn the_crowd_thinks_on_other_cores() {
    let wasm = std::fs::read(std::env::var("FIO_CROWD").unwrap()).unwrap();
    let ways = |cores: usize, alone: bool, frame: u64| {
        let mut game = on(cores, Sandbox::new(&wasm).unwrap());
        let mut host = Still((0..800).map(|i| format!("m{i}")).collect());
        game.start(&mut host);
        if alone {
            game.event(&mut host, &key("H"));
        }
        let mut ticks: Vec<Duration> = (0..90)
            .map(|_| {
                let begun = Instant::now();
                game.tick(&mut host, 0.016);
                let took = begun.elapsed();
                // The rest of the frame, in which the helpers think.
                std::thread::sleep(Duration::from_millis(frame));
                took
            })
            .collect();
        assert_eq!(game.take_fault(), None);
        let steps = limits::FUEL_TICK - game.machine.unwrap().store.get_fuel().unwrap();
        ticks.sort_unstable();
        (ticks[45], ticks[85], steps)
    };
    for (what, cores, alone, frame) in [
        ("by itself", 0, true, 12),
        ("with helpers", 0, false, 12),
        ("with helpers, and no time between ticks", 0, false, 0),
        ("with helpers on one core", 1, false, 12),
    ] {
        let (half, most, steps) = ways(cores, alone, frame);
        println!("800 {what}: a tick takes {half:.2?}, 95 in 100 under {most:.2?}, {steps} steps");
    }
    // The way is the same whoever thinks.
    let play = |cores: usize| {
        let mut game = on(cores, Sandbox::new(&wasm).unwrap());
        let mut host = MockHost::with_monsters(300);
        game.start(&mut host);
        for _ in 0..20 {
            game.tick(&mut host, 0.016);
        }
        assert_eq!(game.take_fault(), None);
        host.calls
    };
    let one = play(1);
    assert!(one.len() > 3_000);
    assert_eq!(play(16), one);
}

/// The longest a tick can wait for helpers: all at the slowest work there is
/// (reads all over their memory), on one core.
#[test]
#[ignore = "measures"]
fn measure_the_wait_for_helpers() {
    // First each fills its memory, 1 MB in a tick; then reads all over
    // half of it for good.
    let help = "(local $x i32) (local $n i32)
        (local.set $n (i32.load (i32.const 8)))
        (i32.store (i32.const 8) (i32.add (local.get $n) (i32.const 1)))
        (if (i32.lt_u (local.get $n) (i32.const 31)) (then
            (drop (memory.grow (i32.const 16)))
            (memory.fill (i32.add (i32.const 16) (i32.mul (local.get $n) (i32.const 0x100000)))
                (i32.const 1) (i32.const 0xffff0)) (return (i64.const 0))))
        (loop $l (local.set $x (i32.add (i32.mul (local.get $x) (i32.const 1103515245)) (i32.const 12345)))
            (drop (i32.load (i32.and (i32.shr_u (local.get $x) (i32.const 3)) (i32.const 0xfffffc))))
            (br $l))
        (i64.const 0)";
    for count in [1, 8] {
        for cores in [1, 0] {
            let mut game = on(cores, helped_by(count, help));
            let mut host = MockHost::default();
            let begun = Instant::now();
            game.start(&mut host);
            let start = begun.elapsed();
            for _ in 0..31 {
                game.tick(&mut host, 0.016);
            }
            game.wait();
            assert!(game.running());
            let begun = Instant::now();
            game.tick(&mut host, 0.016);
            game.tick(&mut host, 0.016);
            println!(
                "{count} helpers, cores {cores}: started in {start:.2?}, a wait of {:.2?}; {:?}",
                begun.elapsed(),
                game.take_fault()
            );
        }
    }
}

// --- Data files ---

fn files() -> Arc<MockFiles> {
    let big = (0..100_000u32).map(|i| i as u8).collect();
    Arc::new(MockFiles::new([
        ("empty", vec![]),
        ("levels/one.txt", b"one!".to_vec()),
        ("levels/two.bin", big),
    ]))
}

/// `$data_size` of a name, or `$data_read` of 4 bytes and what they are.
fn data_asked(files: &Arc<MockFiles>, name: &str, call: &str) -> i32 {
    let escaped: String = name.bytes().map(|b| format!("\\{b:02x}")).collect();
    let data = format!(r#"(data (i32.const 100) "{escaped}")"#);
    let name = format!("(i32.const 100) (i32.const {})", name.len());
    let body = call.replace("NAME", &name);
    answer_with(files.clone(), &mut MockHost::default(), &data, &body)
}

const SIZE: &str = "(call $data_size NAME)";

#[test]
fn data_files_are_read_whole_and_in_parts() {
    let files = files();
    assert_eq!(data_asked(&files, "levels/one.txt", SIZE), 4);
    assert_eq!(data_asked(&files, "empty", SIZE), 0);
    let part = |offset: i64, room: u32| {
        format!("(call $data_read NAME (i32.const {offset}) (i32.const 0) (i32.const {room}))")
    };
    let two = |call: &str| data_asked(&files, "levels/two.bin", call);
    assert_eq!(two(&part(0, 50_000)), 50_000);
    assert_eq!(two(&part(99_990, 50_000)), 10);
    // At the end, past it, and as far past it as can be said.
    for offset in [
        100_000,
        100_001,
        i64::from(i32::MIN),
        -1,
        i64::from(i32::MAX),
    ] {
        assert_eq!(two(&part(offset, 65_536)), 0);
        assert_eq!(two(&part(offset, 0)), 0);
    }
    let kept = format!(
        "(block (result i32) (drop {}) (i32.load (i32.const 0)))",
        part(99_996, 9)
    );
    let last = i32::from_le_bytes([99_996u32, 99_997, 99_998, 99_999].map(|n| n as u8));
    assert_eq!(two(&kept), last);
}

#[test]
fn the_names_of_data_files_can_be_had_in_parts() {
    let list = b"empty\0levels/one.txt\0levels/two.bin\0";
    let names = |offset: i32, room: i32| {
        data_asked(
            &files(),
            "",
            &format!("(call $data_names (i32.const {offset}) (i32.const 0) (i32.const {room}))"),
        )
    };
    assert_eq!(names(0, 1_000), list.len() as i32);
    assert_eq!(names(0, 10), 10);
    assert_eq!(names(30, 1_000), list.len() as i32 - 30);
    assert_eq!((names(-1, 1_000), names(i32::MIN, 1)), (0, 0));
    let read = "(block (result i32) (drop (call $data_names (i32.const 6) (i32.const 0) (i32.const 4))) (i32.load (i32.const 0)))";
    assert_eq!(data_asked(&files(), "", read), i32::from_le_bytes(*b"leve"));
}

/// Whatever name is asked for, Fio's side is only ever given one of its own.
#[test]
fn only_a_name_in_the_list_is_ever_looked_for() {
    let files = files();
    let long = "a/".repeat(2_000);
    for name in [
        "",
        ".",
        "..",
        "../game.wasm",
        "levels/../levels/one.txt",
        "levels/../../../settings.ini",
        "./levels/one.txt",
        "/levels/one.txt",
        "levels//one.txt",
        "levels/one.txt/",
        "levels\\one.txt",
        "..\\..\\settings.ini",
        "C:\\Windows\\win.ini",
        "C:levels/one.txt",
        "\\\\server\\share\\a",
        "/etc/passwd",
        "file:///etc/passwd",
        "Levels/one.txt",
        "levels/ONE.TXT",
        "levels/one.txt ",
        "levels/one.txt.",
        "levels/one.txt\0",
        "levels/one.txt\0.png",
        "levels/one.txt::$DATA",
        "levels/one",
        "levels",
        "game/data/levels/one.txt",
        "NUL",
        "\u{ff0e}\u{ff0e}/a",
        &long,
    ] {
        assert_eq!(data_asked(&files, name, SIZE), -1, "{name:?}");
        let read = "(call $data_read NAME (i32.const 0) (i32.const 0) (i32.const 8))";
        assert_eq!(data_asked(&files, name, read), -1, "{name:?}");
    }
    assert_eq!(files.read_so_far(), [""; 0], "nothing was looked for");
    // Not UTF-8.
    let odd = r#"(data (i32.const 0) "\ff\fe")"#;
    let ask = "(call $data_size (i32.const 0) (i32.const 2))";
    assert_eq!(answer_with(files, &mut MockHost::default(), odd, ask), -1);
}

// --- Who is near ---

/// `$near` of the first `from` monsters and the first `to`, whose handles are
/// at 100 and answers at 20000.
fn near_call(from: i32, to: i32, radius: &str, most: i32, sight: i32, room: i32) -> String {
    format!(
        "(block (result i32) (drop (call $find (i32.const 0) (i32.const 7) (i32.const 100) (i32.const 4500)))
        (call $near (i32.const 100) (i32.const {from}) (i32.const 100) (i32.const {to}) (f64.const {radius})
            (i32.const {most}) (i32.const {sight}) (i32.const 20000) (i32.const {room})))"
    )
}

const MONSTER: &str = r#"(data (i32.const 0) "monster")"#;

#[test]
fn who_is_near_arrives_whole() {
    let mut host = MockHost::with_monsters(5);
    let mut ask = |call: &str| answer(&mut host, MONSTER, call);
    // In a row, 10 apart: 2, 3, 4, 3 and 2 others within 20.
    assert_eq!(ask(&near_call(5, 5, "20", 64, 0, 100)), 14);
    assert_eq!(ask(&near_call(5, 5, "20", 1, 0, 100)), 5);
    assert_eq!(ask(&near_call(2, 5, "1e300", 64, 0, 100)), 8);
    assert_eq!(ask(&near_call(5, 5, "0", 64, 0, 100)), 0);
    // The third pair: the second monster and the first, 10 apart.
    let third = |at: i32| {
        let call = near_call(5, 5, "20", 64, 0, 100);
        format!(
            "(block (result i32) (drop {call}) (i32.load (i32.const {})))",
            20_024 + at
        )
    };
    let got = [0, 4, 8].map(|at| ask(&third(at)));
    assert_eq!(got, [1, 0, 10f32.to_bits() as i32]);
    // Too little room: the count, and the rest by asking.
    let call = near_call(5, 5, "20", 64, 0, 1);
    assert_eq!(ask(&call), 14);
    let rest = format!("(block (result i32) (drop {call}) (drop (call $answer (i32.const 20000) (i32.const 168))) (i32.load (i32.const 20024)))");
    assert_eq!(ask(&rest), 1);
    host.wall = Some(15.0);
    assert_eq!(
        answer(&mut host, MONSTER, &near_call(5, 5, "1e6", 64, 1, 100)),
        8
    );
}

#[test]
fn near_refuses_what_cannot_be() {
    let mut host = MockHost::with_monsters(3);
    let mut ask = |call: &str| answer(&mut host, MONSTER, call);
    for radius in ["nan", "inf", "-inf", "-1", "-1e-300"] {
        assert_eq!(ask(&near_call(3, 3, radius, 8, 1, 10)), -1, "{radius}");
    }
    for [from, to, most] in [[4_097, 3, 8], [3, 4_097, 8], [3, 3, 65], [3, 3, -1]] {
        assert_eq!(ask(&near_call(from, to, "50", most, 0, 10)), -1);
    }
    // Too many long lines for one; as many without them are not.
    assert_eq!(ask(&near_call(3, 4_096, "10000", 8, 1, 10)), -1);
    assert_eq!(ask(&near_call(3, 4_096, "8000", 8, 1, 10)), 6);
    assert_eq!(ask(&near_call(3, 4_096, "10000", 8, 0, 10)), 6);
    assert_eq!(ask(&near_call(0, 3, "50", 8, 0, 10)), 0);
    assert_eq!(ask(&near_call(3, 0, "50", 8, 0, 10)), 0);
    assert_eq!(ask(&near_call(3, 3, "50", 0, 0, 10)), 0);
    // Handles of nobody: past the 3 there are, the memory holds zeros.
    assert_eq!(ask(&near_call(9, 9, "50", 8, 0, 10)), 6);
}

/// Answers `near` as it is told to, and notes what it was asked.
struct Crowd {
    names: Still,
    asked: Vec<(usize, usize)>,
    answer: fn(usize, usize, bool) -> NearAnswer,
}

impl Crowd {
    fn new(count: usize, answer: fn(usize, usize, bool) -> NearAnswer) -> Self {
        let names = (0..count).map(|i| format!("00000000-0000-4000-8000-{i:012x}"));
        Self {
            names: Still(names.collect()),
            asked: Vec::new(),
            answer,
        }
    }
}

#[rustfmt::skip]
impl Host for Crowd {
    fn find(&mut self, kind: &str) -> Vec<String> { self.names.find(kind) }
    fn count(&mut self, kind: &str) -> usize { self.names.count(kind) }
    fn position(&mut self, who: &str) -> Option<[f64; 3]> { self.names.position(who) }
    fn property(&mut self, _: &str, _: &str) -> Option<String> { None }
    fn set_property(&mut self, _: &str, _: &str, _: &str) -> bool { true }
    fn value(&mut self, _: &str, _: &str) -> Option<String> { None }
    fn input(&mut self, _: &str, _: &str, _: &str) -> bool { true }
    fn command(&mut self, _: &str) -> bool { true }
    fn walk(&mut self, _: &str, _: f64, _: f64, _: f64) -> bool { true }
    fn ray(&mut self, _: [f64; 3], _: [f64; 3], _: &str) -> Option<RayHit> { None }
    fn near(&mut self, from: &[String], to: &[String], _: f64, _: u32, sight: bool) -> NearAnswer {
        self.asked.push((from.len(), to.len()));
        (self.answer)(from.len(), to.len(), sight)
    }
    fn listen(&mut self, _: &str, _: &str) {}
    fn log(&mut self, _: &str) {}
    fn random(&mut self) -> f64 { 0.5 }
    fn time(&mut self) -> f64 { 1.0 }
    fn remembered(&mut self) -> String { String::new() }
    fn remember(&mut self, _: &str) {}
}

/// A tick that asks once, of as many as there are.
fn near_tick(from: i32, to: i32, sight: i32) -> Sandbox {
    sandbox(&format!(
        r#"{MONSTER} (func (export "fio_start") (drop (memory.grow (i32.const 100))))
        (func (export "fio_tick") (param f64) (drop {}))"#,
        near_call(from, to, "50", 64, sight, 100_000)
    ))
}

/// Everybody behind a wall from everybody: no part of it may be longer than
/// can be paid for, and it stops when the tick's fuel is gone.
#[test]
fn a_crowd_that_costs_too_much_stops() {
    let worst = |from: usize, to: usize, sight: bool| NearAnswer {
        found: Vec::new(),
        measured: (from * to) as u64,
        lines: if sight { (from * to) as u64 } else { 0 },
    };
    let mut host = Crowd::new(4_096, worst);
    let mut game = near_tick(4_096, 4_096, 1);
    game.start(&mut host);
    game.tick(&mut host, 0.016);
    stopped(&mut game, "more work");
    let pairs: usize = host.asked.iter().map(|(from, to)| from * to).sum();
    let paid = limits::FUEL_TICK / cost_of_a_line();
    assert!((pairs as u64) < paid + 4_096, "{pairs}");
    for (from, to) in &host.asked {
        assert!((from * to) as u64 * cost_of_a_line() <= limits::NEAR_RUN);
    }
    // Counts that cannot be are not a way round it either.
    let mut host = Crowd::new(2, |_, _, _| NearAnswer {
        found: Vec::new(),
        measured: u64::MAX,
        lines: u64::MAX,
    });
    let mut game = near_tick(2, 2, 1);
    game.start(&mut host);
    game.tick(&mut host, 0.016);
    stopped(&mut game, "more work");
}

fn cost_of_a_line() -> u64 {
    limits::cost::NEAR_LINE + limits::cost::NEAR_PAIR
}

/// Asked in parts, the answer is as if asked at once; and what is not an
/// answer is left out.
#[test]
fn a_crowd_asked_in_parts_is_one_crowd() {
    let mut host = Crowd::new(900, |from, to, _| NearAnswer {
        found: (0..from as u32 + 1)
            .map(|i| Near {
                from: i,
                to: if i == 1 { to as u32 } else { 7 },
                distance: if i == 2 { f32::NAN } else { 1.5 },
            })
            .collect(),
        measured: 1,
        lines: 0,
    });
    let mut game = sandbox(&format!(
        r#"{MONSTER} (func (export "fio_start") (i32.store (i32.const 60000) {}))
        (func (export "fio_save") (result i64) (i32.store (i32.const 60004) (i32.load (i32.const 20024)))
            (i32.store (i32.const 60008) (i32.load (i32.const 20020))) (i64.const {}))"#,
        near_call(900, 900, "50", 64, 1, 3_000),
        60_000i64 << 32 | 12
    ));
    game.start(&mut host);
    assert!(host.asked.len() > 5, "{:?}", host.asked);
    assert_eq!(host.asked.iter().map(|a| a.0).sum::<usize>(), 900);
    let kept = game.save();
    assert_eq!(game.take_fault(), None);
    let kept = [0, 4, 8].map(|at| i32::from_le_bytes(kept[at..at + 4].try_into().unwrap()));
    // One of each part names nobody, and one is past its end. The third left
    // is the fourth member of the first part; the second had a NaN.
    assert_eq!(kept, [900 - host.asked.len() as i32, 3, 0]);
}

/// Files whose list or answers are not what they should be.
struct Odd {
    names: Vec<String>,
    answer: fn(&str) -> Option<Arc<[u8]>>,
    read: std::sync::atomic::AtomicUsize,
}

impl Odd {
    fn new(names: Vec<String>, answer: fn(&str) -> Option<Arc<[u8]>>) -> Arc<Self> {
        Arc::new(Self {
            names,
            answer,
            read: 0.into(),
        })
    }
}

impl Files for Odd {
    fn names(&self) -> &[String] {
        &self.names
    }
    fn read(&self, name: &str) -> Option<Arc<[u8]>> {
        self.read.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        (self.answer)(name)
    }
}

/// A tick that asks for the size of `f00000`, `f00001` and on, for ever, of
/// `count` files in turn.
fn reading_flood(files: Arc<Odd>, count: u32) -> (std::time::Duration, usize, Sandbox) {
    let mut game = sandbox(&format!(
        r#"(data (i32.const 0) "f00000")
        (func $digit (param $at i32) (param $n i32) (i32.store8 (local.get $at) (i32.add (i32.const 48) (i32.rem_u (local.get $n) (i32.const 10)))))
        (func (export "fio_tick") (param f64) (local $n i32) (loop $l
            (call $digit (i32.const 5) (local.get $n))
            (call $digit (i32.const 4) (i32.div_u (local.get $n) (i32.const 10)))
            (call $digit (i32.const 3) (i32.div_u (local.get $n) (i32.const 100)))
            (call $digit (i32.const 2) (i32.div_u (local.get $n) (i32.const 1000)))
            (drop (call $data_read (i32.const 0) (i32.const 6) (i32.const 0) (i32.const 100) (i32.const 1)))
            (local.set $n (i32.rem_u (i32.add (local.get $n) (i32.const 1)) (i32.const {count})))
            (br $l)))"#
    ))
    .with_files(files.clone());
    let begun = Instant::now();
    game.tick(&mut MockHost::default(), 0.016);
    let read = files.read.load(std::sync::atomic::Ordering::Relaxed);
    (begun.elapsed(), read, game)
}

fn numbered(count: usize) -> Vec<String> {
    (0..count).map(|i| format!("f{i:05}")).collect()
}

#[test]
fn a_flood_of_reading_stops() {
    // One byte each of many large files in turn: each is paid for whole.
    let large = |_: &str| Some(vec![0; limits::DATA_FILE_BYTES].into());
    let (_, read, mut game) = reading_flood(Odd::new(numbered(3), large), 3);
    assert_eq!(read, 3, "2 of them paid for, and one to find that out");
    stopped(&mut game, "more work");
    let (_, read, mut game) = reading_flood(Odd::new(numbered(3), |_| Some([].into())), 3);
    assert!(read <= 1_000, "{read}");
    stopped(&mut game, "more work");
    // Those that fail may fail late, and cost as much.
    let too_large = |_: &str| Some(vec![0; limits::DATA_FILE_BYTES + 1].into());
    for fails in [too_large, |_: &str| None] {
        let (_, read, mut game) = reading_flood(Odd::new(numbered(9), fails), 9);
        assert_eq!(read, 3);
        stopped(&mut game, "more work");
    }
    // The last one again and again is read once, and one that failed is
    // tried once.
    for answer in [|_: &str| Some([7].into()), |_: &str| None] {
        let (_, read, mut game) = reading_flood(Odd::new(numbered(1), answer), 1);
        assert_eq!(read, 1);
        assert!(!game.running() && game.take_fault().is_some());
    }
}

#[test]
fn a_list_of_data_files_has_limits() {
    let mut names = numbered(limits::DATA_FILES + 5);
    let count = |names: Vec<String>, name: &str| {
        let files = Odd::new(names, |_| Some([1, 2].into()));
        let data = format!(r#"(data (i32.const 0) "{name}")"#);
        let ask = format!("(call $data_size (i32.const 0) (i32.const {}))", name.len());
        answer_with(files, &mut MockHost::default(), &data, &ask)
    };
    assert_eq!(count(names.clone(), "f09999"), 2);
    assert_eq!(count(names.clone(), "f10000"), -1);
    let long = "x".repeat(limits::DATA_NAME);
    names = vec!["a\0b".into(), long.clone(), format!("{long}y")];
    assert_eq!(count(names.clone(), &long), 2);
    assert_eq!(count(names.clone(), &format!("{long}y")), -1);
    assert_eq!(count(names, "a\\00b"), -1);
}

/// None given; the same ones for a fresh one; others for another.
#[test]
fn data_files_go_with_the_game_they_were_given_to() {
    let ask = r#"(data (i32.const 0) "empty")
        (func (export "fio_start") (i32.store (i32.const 100) (call $data_size (i32.const 0) (i32.const 5)))
            (i32.store (i32.const 104) (call $data_names (i32.const 0) (i32.const 1000) (i32.const 1000))))
        (func (export "fio_save") (result i64) (i64.const 429496729608))"#;
    let found = |mut game: Sandbox| {
        game.start(&mut MockHost::default());
        let state = game.save();
        assert_eq!(game.take_fault(), None);
        [0, 4].map(|at| i32::from_le_bytes(state[at..at + 4].try_into().unwrap()))
    };
    let none = sandbox(ask);
    let with = none.fresh().unwrap().with_files(files());
    assert_eq!(found(with.fresh().unwrap()), [0, 36]);
    let other = Arc::new(MockFiles::new([("a", vec![1])]));
    assert_eq!(found(with.fresh().unwrap().with_files(other)), [-1, 2]);
    assert_eq!(found(with), [0, 36]);
    assert_eq!(found(none), [-1, 0]);
}

/// A panic of Fio's while it reads is Fio's, as one of the Host's is.
#[test]
fn a_panic_while_reading_is_not_the_games() {
    let files = Odd::new(numbered(1), |_| panic!("Fio's own"));
    let panic = catch_unwind(AssertUnwindSafe(|| reading_flood(files, 1))).err();
    assert_eq!(panic.unwrap().downcast_ref::<&str>(), Some(&"Fio's own"));
}

/// The SDK names every call, and no other.
#[test]
fn the_sdk_has_every_call() {
    let calls = include_str!("../../../../sdk/fio-game-sdk/src/calls.rs");
    let imports = calls
        .split("imports! {")
        .nth(1)
        .unwrap()
        .split('}')
        .next()
        .unwrap();
    let mut named: Vec<&str> = imports
        .split("fn ")
        .skip(1)
        .map(|f| f.split('(').next().unwrap())
        .collect();
    let mut given = calls::NAMES.to_vec();
    named.sort_unstable();
    given.sort_unstable();
    assert_eq!(named, given);
}

/// `sdk/examples/hello`, built as its README says and named in `FIO_HELLO`.
#[test]
#[ignore = "needs the example built"]
fn the_sdks_example_plays() {
    let wasm = std::fs::read(std::env::var("FIO_HELLO").unwrap()).unwrap();
    let game = Sandbox::new(&wasm).unwrap();
    let mut plain = MockHost::default();
    game.fresh().unwrap().start(&mut plain);
    assert_eq!(plain.log, ["Hello from the game."]);
    let greeting = include_bytes!("../../../../sdk/examples/hello/data/greeting.txt").to_vec();
    let mut game = game.with_files(Arc::new(MockFiles::new([("greeting.txt", greeting)])));
    let mut host = MockHost::with_monsters(800);
    host.objects.push(crate::testing::MockObject {
        id: "!player".into(),
        kind: "player".into(),
        ..Default::default()
    });
    game.start(&mut host);
    assert_eq!(host.log, ["Hello from a file of the game."]);
    assert_eq!(host.calls, ["listen  OnDeath"]);
    let begun = Instant::now();
    game.tick(&mut host, 0.016);
    println!(
        "a tick over 800 with a slow mock host: {:?}",
        begun.elapsed()
    );
    assert_eq!(
        host.calls.len(),
        52,
        "a listen, and a walk for each of the 51 within 500 units"
    );
    let died = Event::Output {
        source: host.objects[3].id.clone(),
        output: "OnDeath".into(),
        value: String::new(),
        activator: "!player".into(),
    };
    game.event(&mut host, &died);
    game.event(&mut host, &died);
    assert_eq!(host.log[2], "Kills: 2");
    assert_eq!(game.before_hit(&hit(10.0)), 10.0);
    game.event(&mut host, &key("G"));
    assert_eq!(game.before_hit(&hit(10.0)), 5.0);
    let state = game.save();
    assert_eq!(state, 2u32.to_le_bytes());
    let mut later = game.fresh().unwrap();
    later.load(&mut host, &state);
    later.event(&mut host, &died);
    assert_eq!(host.log[3], "Kills: 3");
    assert_eq!(game.take_fault().or(later.take_fault()), None);
}

/// All that may be kept, by compiled code: `sdk/tests/big_state`, built as
/// the example is and named in `FIO_BIG_STATE`.
#[test]
#[ignore = "needs the game built"]
fn the_most_that_may_be_kept_is_kept_and_given_back() {
    let wasm = std::fs::read(std::env::var("FIO_BIG_STATE").unwrap()).unwrap();
    let first = Sandbox::new(&wasm).unwrap();
    let mut host = MockHost::default();
    let mut states = Vec::new();
    for (how, way) in [("ready", "R"), ("from its parts", "S")] {
        let time = |what: &str, game: &mut Sandbox, f: &mut dyn FnMut(&mut Sandbox)| {
            let begun = Instant::now();
            f(game);
            let took = begun.elapsed();
            assert_eq!(game.take_fault(), None, "{how}, {what}");
            took
        };
        // The fuel a call took, of what it was given.
        let used =
            |game: &Sandbox, of: u64| of - game.machine.as_ref().unwrap().store.get_fuel().unwrap();
        let mut game = first.fresh().unwrap();
        game.event(&mut host, &key(way));
        time("start", &mut game, &mut |g| g.start(&mut host));
        for _ in 0..10 {
            time("tick", &mut game, &mut |g| g.tick(&mut host, 0.016));
        }
        let mut state = Vec::new();
        for again in ["first", "second"] {
            let took = time("save", &mut game, &mut |g| state = g.save());
            let fuel = used(&game, limits::FUEL_SAVE);
            println!("{how}: the {again} save {took:.2?}, {fuel} steps");
        }
        assert_eq!(state.len(), limits::STATE_BYTES);
        let mut later = first.fresh().unwrap();
        later.event(&mut host, &key(way));
        let took = time("load", &mut later, &mut |g| g.load(&mut host, &state));
        println!(
            "{how}: load {took:.2?}, {} steps",
            used(&later, limits::FUEL_START)
        );
        assert!(later.save() == state);
        // It goes on as the one that was saved does.
        for game in [&mut game, &mut later] {
            game.tick(&mut host, 0.016);
        }
        assert!(later.save().len() == state.len() && later.running());
        states.push(state);
    }
    assert!(states[0] == states[1], "both ways keep the same");
}

/// How long things take, for the figures in [`limits`]. The interpreter is
/// optimised in every build; this crate is not in a test's.
#[test]
#[ignore = "measures"]
fn measure() {
    // What a table costs.
    for n in [1, limits::TABLE_ITEMS / 3, limits::TABLE_ITEMS] {
        let wasm = module(&format!(
            "(func $f) (table {n} {n} funcref) (elem (i32.const 0) func {})",
            "$f ".repeat(n)
        ));
        let game = Sandbox::new(&wasm).unwrap();
        let (before, begun) = (resident(), Instant::now());
        let twenty: Vec<_> = (0..20).map(|_| game.fresh().unwrap()).collect();
        println!(
            "a table of {n}: {:?} to make afresh, {} KB",
            begun.elapsed() / 20,
            (resident() - before) / twenty.len() as i64
        );
    }
    let mut game = sandbox(BUSY);
    let mut host = Still(
        (0..800)
            .map(|i| format!("00000000-0000-4000-8000-{i:012x}"))
            .collect(),
    );
    game.start(&mut host);
    for _ in 0..50 {
        game.tick(&mut host, 0.016);
    }
    let begun = Instant::now();
    for _ in 0..500 {
        game.tick(&mut host, 0.016);
    }
    println!(
        "find, 800 places at once, some sums and 800 walks: {:?} a tick",
        begun.elapsed() / 500
    );
    let begun = Instant::now();
    for _ in 0..10_000 {
        game.before_hit(&hit(1.0));
    }
    println!("a hit: {:?}", begun.elapsed() / 10_000);
    assert_eq!(game.take_fault(), None);

    // 800 against 800, 10 found for each and 12 lines drawn for them.
    let mut crowd = Crowd::new(800, |from, to, _| NearAnswer {
        found: (0..from as u32 * 10)
            .map(|i| Near {
                from: i / 10,
                to: i % to as u32,
                distance: 1.0,
            })
            .collect(),
        measured: from as u64 * 30,
        lines: from as u64 * 12,
    });
    let mut game = near_tick(800, 800, 1);
    game.start(&mut crowd);
    let begun = Instant::now();
    for _ in 0..100 {
        game.tick(&mut crowd, 0.016);
    }
    let took = begun.elapsed() / 100;
    let fuel = limits::FUEL_TICK - game.machine.as_ref().unwrap().store.get_fuel().unwrap();
    println!(
        "who can see whom, 800 and 800, without Fio's part: {took:?}, {fuel} steps, in {} parts",
        crowd.asked.len() / 100
    );

    // The time a whole tick's fuel can be made to last.
    for (what, body) in [
        ("nothing", "(br $l)"),
        ("division", "(local.set $x (i32.div_u (i32.const 1000000007) (i32.or (local.get $x) (i32.const 1)))) (br $l)"),
        ("square roots", "(local.set $f (f64.sqrt (f64.add (local.get $f) (f64.const 2)))) (br $l)"),
        ("calls", "(call $leaf) (br $l)"),
        ("far reads", "(local.set $x (i32.add (i32.mul (local.get $x) (i32.const 1664525)) (i32.const 1013904223)))
            (local.set $x (i32.xor (local.get $x) (i32.load (i32.and (local.get $x) (i32.const 0x3fffffc))))) (br $l)"),
        ("far writes", "(local.set $x (i32.add (i32.mul (local.get $x) (i32.const 1664525)) (i32.const 1013904223)))
            (i32.store (i32.and (local.get $x) (i32.const 0x3fffffc)) (local.get $x)) (br $l)"),
        ("fills", "(memory.fill (i32.const 0) (i32.const 1) (i32.const 0x3ffffff)) (br $l)"),
        ("small fills", "(memory.fill (i32.const 0) (i32.const 1) (i32.const 15)) (br $l)"),
        ("big frames", "(call $wide) (br $l)"),
        ("parameters", "(call $many PARAMS) (br $l)"),
        ("growing", "(drop (memory.grow (i32.const 1))) (drop (memory.grow (i32.const 0))) (br $l)"),
        ("copies", "(memory.copy (i32.const 1) (i32.const 33554432) (i32.const 0x1fffffe)) (br $l)"),
        ("finds", "(drop (call $find (i32.const 0) (i32.const 0) (i32.const 0) (i32.const 1000))) (br $l)"),
        ("places", "(drop (call $positions (i32.const 0) (i32.const 1000) (i32.const 8000))) (br $l)"),
        ("rays", "(drop (call $ray (i32.const 0) (i32.const 0) (i32.const 0))) (br $l)"),
        ("time", "(drop (call $time)) (br $l)"),
        ("names", "(drop (call $object (i32.const 0) (i32.const 200))) (br $l)"),
    ] {
        let mut game = sandbox(&format!(
            r#"(func $leaf) (func $wide (local {}))  (func $many (param {}))
            (func (export "fio_start") (drop (memory.grow (i32.const {}))))
            (func (export "fio_tick") (param f64) (local $x i32) (local $f f64) (loop $l {}))"#,
            "i64 ".repeat(10_000),
            "i64 ".repeat(32),
            if what == "growing" { 1 } else { 1023 },
            body.replace("PARAMS", &"(i64.const 7) ".repeat(32)),
        ));
        game.start(&mut host);
        let begun = Instant::now();
        game.tick(&mut host, 0.016);
        println!("a tick's fuel on {what}: {:?} {:?}", begun.elapsed(), game.take_fault());
    }

    let begun = Instant::now();
    let game = sandbox(BUSY);
    println!("a small module: {:?}", begun.elapsed());
    let begun = Instant::now();
    drop(game.fresh());
    println!("afresh: {:?}", begun.elapsed());
}

/// The time and memory a module within the limits can take to check and
/// compile, for the figures in [`limits`]. Alone, in an optimised build.
#[test]
#[ignore = "measures"]
fn measure_compiling() {
    // As many of `each` as fill half a module that has `rest` as well: a
    // function cannot be over 7.3 MB, so what is one here is there twice.
    let fill = |each: &str, bytes: usize, rest: usize| {
        each.repeat((limits::MODULE_BYTES / 2 - 400 - rest) / bytes)
    };
    let function = |body: &str| format!("(func (param i32) (local i32) {body})");
    let gets = "local.get 0 ".repeat(490);
    let drops = "drop ".repeat(490);
    let blocks =
        |n: usize, body: &str| format!("{} {body} {}", "block ".repeat(n), "end ".repeat(n));
    let sum = "(local.set 1 (i32.add (local.get 0) (local.get 1)))";
    // As compilers write it: loads, sums, a branch, a call, a store.
    let ordinary = format!(
        "(func (param i32 i32) (result i32) (local i32 i32 i32 f64 f64) {} (i32.add (local.get 4) (local.get 2)))",
        "(block (br_if 0 (i32.eqz (local.get 0)))
          (loop (local.set 2 (i32.load offset=8 (i32.add (local.get 0) (i32.shl (local.get 3) (i32.const 2)))))
            (local.set 5 (f64.add (local.get 5) (f64.mul (f64.load offset=16 (local.get 2)) (f64.const 0.5))))
            (if (i32.lt_s (local.get 2) (local.get 1)) (then (local.set 4 (call 0)))
              (else (i32.store offset=4 (local.get 0) (local.get 2))))
            (br_if 0 (i32.lt_u (local.tee 3 (i32.add (local.get 3) (i32.const 1))) (local.get 1)))))
        (f64.store (local.get 0) (local.get 5))"
            .repeat(11)
    );
    let cases: [(&str, &dyn Fn() -> String); 20] = [
        ("ordinary code", &|| fill(&ordinary, 940, 0)),
        ("one long function", &|| function(&fill(sum, 7, 0))),
        ("smallest functions", &|| {
            "(func)".repeat(limits::FUNCTIONS as usize / 2 - 1)
        }),
        ("blocks over values", &|| {
            function(&format!("{gets} {} {drops}", fill("block end ", 3, 1_500)))
        }),
        ("sets over values", &|| {
            function(&fill(
                &format!("{gets} (local.set 0 (i32.const 1)) {drops}"),
                1_474,
                0,
            ))
        }),
        ("tees over values", &|| {
            function(&fill(
                &format!(
                    "{gets} {} {drops}",
                    "(drop (local.tee 0 (i32.const 1)))".repeat(400)
                ),
                3_470,
                0,
            ))
        }),
        ("deep blocks", &|| {
            fill(&function(&blocks(1_990, "")), 5_990, 0)
        }),
        ("deep blocks over values", &|| {
            function(&format!(
                "{gets} {} {drops}",
                fill(&blocks(1_990, ""), 5_970, 1_500)
            ))
        }),
        ("tables of branches", &|| {
            function(&blocks(
                120,
                &fill(
                    &format!(
                        "block (br_table {} (local.get 0)) end ",
                        "100 ".repeat(1_000)
                    ),
                    1_009,
                    400,
                ),
            ))
        }),
        ("tables with values", &|| {
            function(&format!(
                "(drop {})",
                (0..120).fold(
                    fill(
                        &format!(
                            "(block (result i32) (br_table {} (i32.const 1) (local.get 0)))",
                            "0 ".repeat(1_000)
                        )
                        .replace("(block", "(drop (block")
                        .replace("get 0)))", "get 0))))"),
                        1_011,
                        1_000
                    ) + "(i32.const 1)",
                    |body, _| format!("(block (result i32) {body})")
                )
            ))
        }),
        ("ifs", &|| {
            function(&fill("(if (local.get 0) (then) (else))", 6, 0))
        }),
        ("constants", &|| {
            function(&fill("(drop (i64.const 1234567890123456789))", 11, 0))
        }),
        ("ifs without an else", &|| {
            function(&fill("(if (local.get 0) (then))", 5, 0))
        }),
        ("loops", &|| function(&fill("loop end ", 3, 0))),
        ("branches", &|| {
            function(&fill("(br_if 0 (local.get 0))", 4, 0))
        }),
        ("grows", &|| {
            function(&fill("(drop (memory.grow (i32.const 0)))", 5, 0))
        }),
        ("sizes", &|| function(&fill("(drop (memory.size))", 3, 0))),
        ("calls of nothing", &|| {
            format!("{} (func)", function(&fill("(call 2) ", 2, 100)))
        }),
        ("stores", &|| {
            function(&fill("(i64.store (i32.const 0) (i64.const 0))", 7, 0))
        }),
        ("calls", &|| function(&fill("(drop (call 0))", 3, 0))),
    ];
    // One at a time: a text is many times its module.
    let cases = cases.into_iter().map(|(what, body)| {
        let body = body();
        let wasm = wat::parse_str(format!(
            r#"(module (memory (export "memory") 1) (func (export "fio_api") (result i32) (i32.const 1)) {body} {body})"#
        ));
        (what, wasm.unwrap_or_else(|e| panic!("{what}: {e}")))
    });
    // 10,000 variables are 4 bytes of a module, and far too many of a text.
    let half = limits::MODULE_BYTES / 2 - 400;
    let (mut gets, mut sets) = (Vec::new(), Vec::new());
    for i in 9_000..9_490 {
        gets.extend([&[0x20][..], &leb(i)].concat());
        sets.extend([&[0x21][..], &leb(i)].concat());
    }
    let stack = [gets, sets].concat();
    let of_variables = [
        ("many variables", with_variables(1_999, &[1; 5_000])),
        (
            "many variables and blocks",
            with_variables(2, &[2, 0x40, 0x0b].repeat(half / 3)),
        ),
        (
            "many variables and sets",
            with_variables(2, &[0x20, 0xc0, 0x3e, 0x21, 0xa8, 0x46].repeat(half / 6)),
        ),
        (
            "many variables on the stack",
            with_variables(2, &stack.repeat(half / stack.len())),
        ),
        (
            "many variables on the stack, often",
            with_variables(1_999, &stack),
        ),
    ];
    for (what, wasm) in cases.chain(of_variables) {
        let said = by_itself("measure_module", &wasm);
        let line = said
            .lines()
            .find(|l| l.contains(" in all"))
            .unwrap_or(&said);
        println!("{what}: {}", line.rsplit("... ").next().unwrap());
    }
}

/// What a test of this file says, run in a program of its own with a module
/// in `FIO_MODULE`: the memory it takes is then its own, and not what the
/// making of the module left behind.
fn by_itself(test: &str, wasm: &[u8]) -> String {
    let file = std::env::temp_dir().join(format!("fio-game-{}.wasm", std::process::id()));
    std::fs::write(&file, wasm).unwrap();
    let run = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--nocapture", "--exact"])
        .arg(format!("sandbox::tests::{test}"))
        .env("FIO_MODULE", &file)
        .output()
        .unwrap();
    std::fs::remove_file(&file).unwrap();
    assert!(run.status.success(), "{run:?}");
    String::from_utf8_lossy(&run.stdout).into_owned()
}

fn leb(mut n: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    loop {
        bytes.push(n as u8 & 0x7f | if n > 0x7f { 0x80 } else { 0 });
        n >>= 7;
        if n == 0 {
            return bytes;
        }
    }
}

/// A module of `count` functions of 10,000 variables, all with this `code`.
fn with_variables(count: usize, code: &[u8]) -> Vec<u8> {
    let section = |id: u8, body: Vec<u8>| [vec![id], leb(body.len()), body].concat();
    let body = [&[1][..], &leb(10_000), &[0x7f], code, &[0x0b]].concat();
    let one = [leb(body.len()), body].concat();
    [
        b"\0asm\x01\0\0\0".to_vec(),
        section(1, b"\x02\x60\0\x01\x7f\x60\0\0".to_vec()),
        section(3, [leb(count + 1), vec![0], vec![1; count]].concat()),
        section(5, vec![1, 0, 1]),
        section(7, b"\x02\x06memory\x02\0\x07fio_api\0\0".to_vec()),
        section(
            10,
            [
                leb(count + 1),
                b"\x04\0\x41\x01\x0b".to_vec(),
                one.repeat(count),
            ]
            .concat(),
        ),
    ]
    .concat()
}

/// The most memory one game can make Fio hold: a module at every limit of
/// [`limits`] at once. (Its own 64 MB are among it and
/// 32 MB for each of 8 helpers, and each byte is used.)
#[test]
#[ignore = "measures"]
fn measure_one_at_every_limit() {
    let Ok(file) = std::env::var("FIO_MODULE") else {
        let ifs = "(if (local.get 0) (then) (else))".repeat(1_000_000);
        let wasm = module(&format!(
            r#"(func (param i32) {ifs}) (func (param i32) {ifs})
        (table 20000 funcref) (global $n (mut i32) (i32.const 0))
        (func $next (global.set $n (i32.add (global.get $n) (i32.const 1)))
            (i32.store (i32.const 200) (i32.and (global.get $n) (i32.const 0x7f7f)))
            (i32.store (i32.const 204) (i32.and (i32.shr_u (global.get $n) (i32.const 7)) (i32.const 0x7f7f))))
        (func (export "fio_help") (param i32 i32) (result i64)
            (i32.store (i32.const 8) (i32.add (i32.load (i32.const 8)) (i32.const 1)))
            (if (i32.lt_u (i32.load (i32.const 8)) (i32.const 32)) (then
                (drop (memory.grow (i32.const 16)))
                (memory.fill (i32.mul (i32.load (i32.const 8)) (i32.const 0x100000)) (i32.const 1) (i32.const 0x10000))
                (memory.fill (i32.add (i32.const 0x10000) (i32.mul (i32.sub (i32.load (i32.const 8)) (i32.const 1)) (i32.const 0x100000)))
                    (i32.const 1) (i32.const 0x100000))))
            (i64.const 0))
        (func (export "fio_start") (drop (call $helpers (i32.const 8))) (drop (memory.grow (i32.const 1023)))
            (memory.fill (i32.const 200) (i32.const 97) (i32.const 0x3ffff00))
            (memory.fill (i32.const 5000) (i32.const 48) (i32.const 1024)))
        (func (export "fio_tick") (param f64) (local $i i32)
            (loop $h (drop (call $give (local.get $i) (i32.const 0) (i32.const 0)))
                (br_if $h (i32.lt_u (local.tee $i (i32.add (local.get $i) (i32.const 1))) (i32.const 8))))
            (local.set $i (i32.const 0))
            (if (i32.eqz (global.get $n)) (then (drop (call $data_size (i32.const 5000) (i32.const 1024)))))
            (loop $l (call $next)
                (if (i32.le_u (global.get $n) (i32.const 100000))
                    (then (drop (call $object (i32.const 200) (i32.const 256)))
                        (drop (call $set_property (i32.const 1) (i32.const 200) (i32.const 256) (i32.const 200) (i32.const 0)))))
                (br_if $l (i32.lt_u (local.tee $i (i32.add (local.get $i) (i32.const 1))) (i32.const 5000)))))
        (func (export "fio_save") (result i64) (i64.const {}))"#,
            limits::STATE_BYTES
        ));
        println!("{:.1} MB of module", wasm.len() as f64 / 1_048_576.0);
        println!("{}", by_itself("measure_one_at_every_limit", &wasm));
        return;
    };
    let wasm = std::fs::read(file).unwrap();
    let names = (0..limits::DATA_FILES).map(|i| format!("{i:0>width$}", width = limits::DATA_NAME));
    let files = Odd::new(names.collect(), |_| {
        Some(vec![1; limits::DATA_FILE_BYTES].into())
    });
    let mut host = Still(Vec::new());
    let (before, _) = (
        memory_now("VmRSS"),
        std::fs::write("/proc/self/clear_refs", "5"),
    );
    let mut game = Sandbox::new(&wasm).unwrap().with_files(files);
    println!(
        "compiled: {} MB",
        memory_now("VmRSS").saturating_sub(before)
    );
    game.start(&mut host);
    println!(
        "its memory full: {} MB",
        memory_now("VmRSS").saturating_sub(before)
    );
    let mut fault = None;
    for _ in 0..100 {
        game.tick(&mut host, 0.016);
        fault = game.take_fault();
        if fault.is_some() {
            break;
        }
        // The most there is just before it is stopped, or for good.
        println!(
            "a tick later: {} MB",
            memory_now("VmRSS").saturating_sub(before)
        );
    }
    println!(
        "{fault:?}; {} MB at the most",
        memory_now("VmHWM").saturating_sub(before)
    );
    drop(game);
    println!(
        "stopped and dropped: {} MB",
        memory_now("VmRSS").saturating_sub(before)
    );
}

/// The same for a module in a file, named in `FIO_MODULE`.
#[test]
#[ignore = "measures"]
fn measure_module() {
    let Ok(wasm) = std::env::var("FIO_MODULE").map(|f| std::fs::read(f).unwrap()) else {
        return;
    };
    let before = memory_now("VmRSS");
    let begun = Instant::now();
    let checked = gate::check(&wasm);
    let gate = begun.elapsed();
    let begun = Instant::now();
    let made = Sandbox::new(&wasm);
    let all = begun.elapsed();
    println!(
        "{:.1} MB; {gate:.2?} to check, {all:.2?} in all; {} MB at the most, {} MB kept; {}",
        wasm.len() as f64 / 1_048_576.0,
        memory_now("VmHWM").saturating_sub(before),
        memory_now("VmRSS").saturating_sub(before),
        checked.err().or(made.err()).unwrap_or("taken".into())
    );
}

/// KB of memory in use (0 where that is not to be read).
fn resident() -> i64 {
    let text = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    text.split(' ').nth(1).and_then(|n| n.parse::<i64>().ok()).unwrap_or(0) * 4
}

/// Of this program, in MB; 0 where there is no telling.
fn memory_now(what: &str) -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find(|l| l.starts_with(what));
    line.and_then(|l| l.split_whitespace().nth(1)?.parse::<usize>().ok())
        .unwrap_or(0)
        / 1024
}

/// Answers at no cost, so that what is measured is the sandbox.
struct Still(Vec<String>);

#[rustfmt::skip]
impl Host for Still {
    fn find(&mut self, _: &str) -> Vec<String> { self.0.clone() }
    fn count(&mut self, _: &str) -> usize { self.0.len() }
    fn position(&mut self, _: &str) -> Option<[f64; 3]> { Some([1.0, 2.0, 3.0]) }
    fn property(&mut self, _: &str, _: &str) -> Option<String> { None }
    fn set_property(&mut self, _: &str, _: &str, _: &str) -> bool { true }
    fn value(&mut self, _: &str, _: &str) -> Option<String> { None }
    fn input(&mut self, _: &str, _: &str, _: &str) -> bool { true }
    fn command(&mut self, _: &str) -> bool { true }
    fn walk(&mut self, _: &str, _: f64, _: f64, _: f64) -> bool { true }
    fn ray(&mut self, _: [f64; 3], _: [f64; 3], _: &str) -> Option<RayHit> { None }
    fn near(&mut self, _: &[String], _: &[String], _: f64, _: u32, _: bool) -> NearAnswer { NearAnswer::default() }
    fn listen(&mut self, _: &str, _: &str) {}
    fn log(&mut self, _: &str) {}
    fn random(&mut self) -> f64 { 0.5 }
    fn time(&mut self) -> f64 { 1.0 }
    fn remembered(&mut self) -> String { String::new() }
    fn remember(&mut self, _: &str) {}
}

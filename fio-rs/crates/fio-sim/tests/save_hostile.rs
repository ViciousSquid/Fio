//! Saved games damaged or edited by hand, any field of them: refused, or put
//! back as well as they can be, and the play goes on.

use fio_format::savegame as doc;
use fio_json::{Map, Value};
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::World;
use std::time::Instant;

fn dice(mut seed: u64) -> impl FnMut(usize) -> usize {
    move |n| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n.max(1) as u64) as usize
    }
}

/// Walk down to some place in `v` and put something odd there. (An array of
/// a level is long: one step down is as likely as any other.)
fn damage(v: &mut Value, any: &mut dyn FnMut(usize) -> usize, depth: usize) {
    let stop = depth > 0 && any(6) == 0;
    match v {
        Value::Object(m) if !m.is_empty() && !stop => {
            let key = m.iter().nth(any(m.len())).unwrap().0.to_string();
            if any(12) == 0 {
                m.remove(&key);
            } else {
                damage(m.get_mut(&key).unwrap(), any, depth + 1);
            }
        }
        Value::Array(a) if !a.is_empty() && !stop => {
            let i = any(a.len());
            match any(12) {
                0 => drop(a.remove(i)),
                1 => a.push(a[i].clone()),
                _ => damage(&mut a[i], any, depth + 1),
            }
        }
        _ => {
            let odd = [
                "1e308", "-1e308", "1e-320", "-0.0", "9223372036854775807", "-9223372036854775808", "99999999999999999999999", "0", "-1", "1e6", "null", "true",
                "\"\"", "\"é\\u0000\"", "[]", "{}", "[[]]", "[1e308,-1e308,1e308]", "[0,0,0]", "[1]", "\"player\"", "\"inf\"", "4294967296", "0.5",
            ];
            *v = fio_json::parse(odd[any(odd.len())]).unwrap();
        }
    }
}

/// Where a NaN or an infinity is: a save with one is not written.
fn not_finite(v: &Value, at: String, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => m.iter().for_each(|(k, v)| not_finite(v, format!("{at}/{k}"), out)),
        Value::Array(a) => a.iter().enumerate().for_each(|(i, v)| not_finite(v, format!("{at}/{i}"), out)),
        Value::Float(f) if !f.is_finite() => out.push(format!("{at} = {f}")),
        _ => {}
    }
}

fn step(s: &mut PlaySession, w: &mut World, ticks: usize) {
    for _ in 0..ticks {
        s.step(w, &TickInput::default());
        s.step_monster_ai(w);
    }
}

fn fuzz(map: &str, rounds: usize, seconds: u64, seed: u64) {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../maps").join(map);
    let level = fio_json::parse_bytes(&std::fs::read(file).unwrap()).unwrap();
    let fresh = || {
        let mut w = World::from_level(&level).unwrap();
        let mut s = PlaySession::start(&mut w).unwrap();
        step(&mut s, &mut w, 40);
        (s, w)
    };
    let (mut s, mut w) = fresh();
    let whole: Map = s.capture_save(&w, map, "2026-12-23T10:00:00");
    let mut any = dice(seed);
    let began = Instant::now();
    let (mut n, mut taken, mut slowest) = (0, 0, 0.0f64);
    while n < rounds && began.elapsed().as_secs() < seconds {
        if n % 40 == 39 {
            (s, w) = fresh();
        }
        n += 1;
        let mut save = Value::Object(whole.clone());
        for _ in 0..1 + any(4) {
            // The records of the level are most of it: the rest gets its due.
            let part = ["runtime", "runtime", "player", "level", ""][any(5)];
            match save.as_object_mut().unwrap().get_mut(part) {
                Some(v) => damage(v, &mut any, 0),
                None => damage(&mut save, &mut any, 0),
            }
            if save.as_object().is_none() {
                break;
            }
        }
        let text = fio_json::dumps(&save, &doc::save_layout());
        let one = Instant::now();
        let Ok(read) = doc::read_text("test.fiosave", &text) else { continue };
        let Ok(plan) = doc::plan(read, None, map, true) else { continue };
        taken += 1;
        s.restore_save(&mut w, plan);
        step(&mut s, &mut w, 3);
        slowest = slowest.max(one.elapsed().as_secs_f64());
        assert!(slowest < 10.0, "{map}, round {n}: {slowest} s");
        // And what comes of it can be saved and read.
        if n % 3 == 0 {
            let again = Value::Object(s.capture_save(&w, map, "2026-12-23T10:00:01"));
            let mut odd = Vec::new();
            not_finite(&again, String::new(), &mut odd);
            assert!(odd.is_empty(), "{map}, round {n}: {odd:?}");
            assert!(doc::read_text("test.fiosave", &fio_json::dumps(&again, &doc::save_layout())).is_ok(), "{map}, round {n}");
        }
    }
    println!("{map}: {n} saves, {taken} taken, the slowest {slowest:.2} s");
}

#[test]
fn damaged_saves_do_no_harm() {
    for (i, map) in ["Elevator_Test.json", "physics_test.json", "MonsterTest.json", "Spawner_Test.json", "gravity_test.json", "button_test.json", "Portal_Test.json"].iter().enumerate() {
        fuzz(map, 4000, 7, 0x9E37_79B9 + i as u64);
    }
}

/// A clock or a place past all sense is not taken: the play could never have
/// been saved again.
#[test]
fn what_a_damaged_save_leaves_can_be_saved() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../maps/MonsterTest.json");
    let mut w = World::from_level(&fio_json::parse_bytes(&std::fs::read(file).unwrap()).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    step(&mut s, &mut w, 5);
    let mut save = s.capture_save(&w, "m.json", "2026-12-23T10:00:00");
    let runtime = save.get_mut("runtime").unwrap().as_object_mut().unwrap();
    let lights = runtime.get_mut("texture_lights").unwrap().as_object_mut().unwrap();
    lights.insert("clock", Value::from("inf"));
    let rust = runtime.get_mut("rust").unwrap().as_object_mut().unwrap();
    rust.insert("clock", Value::Float(-1.7e308));
    rust.insert("last_shot", Value::Float(1.7e308));
    s.restore_save(&mut w, doc::plan(save, None, "m.json", true).unwrap());
    step(&mut s, &mut w, 5);
    let mut odd = Vec::new();
    not_finite(&Value::Object(s.capture_save(&w, "m.json", "2026-12-23T10:00:01")), String::new(), &mut odd);
    assert!(odd.is_empty(), "{odd:?}");
}

/// For a while longer, by hand.
#[test]
#[ignore = "long"]
fn damaged_saves_do_no_harm_for_long() {
    for (i, map) in ["Elevator_Test.json", "physics_test.json", "MonsterTest.json", "Spawner_Test.json", "gravity_test.json", "button_test.json", "Portal_Test.json", "Key_Test.json"].iter().enumerate() {
        fuzz(map, 100_000, 60, 0xABCD_1234 + i as u64);
    }
}

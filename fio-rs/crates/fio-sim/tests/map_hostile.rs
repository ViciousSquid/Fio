//! Maps damaged or edited by hand, any field of them: refused, or played as
//! well as they can be.

use fio_format::validation;
use fio_json::Value;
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

/// The most memory this program has held, in MB (Linux; 0 elsewhere).
fn peak() -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let line = status.lines().find_map(|l| l.strip_prefix("VmHWM:"));
    line.and_then(|l| l.trim().trim_end_matches("kB").trim().parse::<usize>().ok()).unwrap_or(0) / 1024
}

fn fuzz(map: &str, rounds: usize, seconds: u64, seed: u64) {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../maps").join(map);
    let level = fio_json::parse_bytes(&std::fs::read(file).unwrap()).unwrap();
    let mut any = dice(seed);
    let began = Instant::now();
    let (mut n, mut played, mut slowest) = (0, 0, 0.0f64);
    while n < rounds && began.elapsed().as_secs() < seconds {
        n += 1;
        let mut level = level.clone();
        for _ in 0..1 + any(4) {
            let part = ["brushes", "things", "things", "terrain", "logic", ""][any(6)];
            match level.as_object_mut().unwrap().get_mut(part) {
                Some(v) => damage(v, &mut any, 0),
                None => damage(&mut level, &mut any, 0),
            }
            if level.as_object().is_none() {
                break;
            }
        }
        if validation::validate_map(&level).is_err() {
            continue;
        }
        let one = Instant::now();
        let Ok(mut w) = World::from_level(&level) else { continue };
        let Some(mut s) = PlaySession::start(&mut w) else { continue };
        played += 1;
        for _ in 0..6 {
            s.step(&mut w, &TickInput { shoot: true, ..Default::default() });
            s.step_monster_ai(&mut w);
        }
        for chain in [fio_nav::paths::patrols(&w), fio_nav::mover_paths(&w)] {
            assert!(chain.len() <= w.things.len() + w.brushes.len());
        }
        let _ = fio_nav::Scene::of(&w, None).solids.len();
        slowest = slowest.max(one.elapsed().as_secs_f64());
        assert!(slowest < 10.0, "{map}, round {n}: {slowest} s");
    }
    println!("{map}: {n} maps, {played} played, the slowest {slowest:.2} s, {} MB", peak());
    assert!(peak() < 2000, "{} MB", peak());
}

const MAPS: [&str; 9] =
    ["Elevator_Test.json", "physics_test.json", "MonsterTest.json", "Spawner_Test.json", "gravity_test.json", "button_test.json", "Portal_Test.json", "Terrain_Test_small.json", "Wet_Decal_Test.json"];

#[test]
fn damaged_maps_do_no_harm() {
    for (i, map) in MAPS.iter().enumerate() {
        fuzz(map, 4000, 5, 0x51_7CC1 + i as u64);
    }
}

/// For a while longer, by hand.
#[test]
#[ignore = "long"]
fn damaged_maps_do_no_harm_for_long() {
    for (i, map) in MAPS.iter().enumerate() {
        fuzz(map, 1_000_000, 50, 0x9_1234_5678 + i as u64);
    }
}

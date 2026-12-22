//! The Procedural Map Generator against Python's (`diff/fixtures/procedural`,
//! written by `diff/python/emit_procedural_fixtures.py`).

use fio_app::procedural::{create_map, Params, Rules};
use fio_json::{dumps_compact, Value};

fn fixture() -> Value {
    let p = fio_diff::workspace_root().join("diff/fixtures/procedural/maps.json");
    fio_json::parse_bytes(&std::fs::read(p).unwrap()).unwrap()
}

fn exists() -> impl FnMut(&str) -> bool {
    let mut assets = fio_sim::assets::Assets::new(&fio_sim::assets::default_project_root());
    move |n| assets.exists(&format!("assets/textures/{n}"))
}

/// zlib's `crc32`.
fn crc32(data: &[u8]) -> u32 {
    let mut c = !0u32;
    for b in data {
        c ^= *b as u32;
        for _ in 0..8 {
            c = (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg());
        }
    }
    !c
}

fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).unwrap().as_array().unwrap()
}

#[test]
fn settings_are_held_in_range_as_python_holds_them() {
    for case in list(&fixture(), "settings") {
        let [given, wanted] = &case.as_array().unwrap()[..] else {
            panic!()
        };
        let got = Params::from_value(Some(given)).to_value();
        assert_eq!(dumps_compact(&got), dumps_compact(wanted), "{given:?}");
    }
}

#[test]
fn the_same_settings_and_seed_make_pythons_map() {
    let f = fixture();
    let whole = list(&f, "whole");
    let make = |params: &Value, seed: &Value| {
        let p = Params::from_value(Some(params));
        create_map(&p, seed.as_i64().unwrap(), Rules::Python, exists())
    };
    let map = make(&whole[0], &whole[1]);
    for k in ["brushes", "things"] {
        for (a, b) in list(&map, k).iter().zip(list(&whole[2], k)) {
            assert_eq!(dumps_compact(a), dumps_compact(b));
        }
    }
    assert_eq!(dumps_compact(&map), dumps_compact(&whole[2]));
    let mut kinds = [0; 2];
    for case in list(&f, "maps") {
        let c = case.as_array().unwrap();
        let text = dumps_compact(&make(&c[0], &c[1]));
        let (n, crc) = (c[2].as_i64().unwrap(), c[3].as_i64().unwrap());
        assert_eq!(
            (text.len() as i64, crc32(text.as_bytes()) as i64),
            (n, crc),
            "{case:?}"
        );
        kinds[0] += text.contains("_platform") as usize;
        kinds[1] += text.contains("ammo_prop") as usize;
    }
    assert!(kinds.iter().all(|n| *n > 10), "{kinds:?}");
}

/// What Python makes inside a staircase stands on it, and steps take the
/// map's random textures.
#[test]
fn nothing_is_made_inside_the_steps() {
    let num = |v: &Value, i: usize| v.as_array().unwrap()[i].as_f64().unwrap();
    let mut inside = [0; 2];
    for seed in 0..60 {
        let p = Params {
            enable_floors: true,
            floor_room_count: 16,
            random_floor_texture: true,
            monster_count: 20,
            ..Params::default()
        };
        for (k, rules) in [Rules::Python, Rules::Fixed].into_iter().enumerate() {
            let map = create_map(&p, seed, rules, exists());
            let id = |b: &Value| b.get("id").and_then(Value::as_str).unwrap().to_string();
            let steps: Vec<&Value> = list(&map, "brushes")
                .iter()
                .filter(|b| id(b).contains("_step_"))
                .collect();
            let ground = &list(&map, "brushes")[0];
            let top = |b: &Value| b.get("textures").unwrap().get("top").cloned();
            if rules == Rules::Fixed {
                assert!(steps.iter().all(|b| top(b) == top(ground)));
            }
            for t in list(&map, "things") {
                let at = t.get("pos").unwrap();
                let within = |b: &Value| {
                    let (pos, size) = (b.get("pos").unwrap(), b.get("size").unwrap());
                    (0..3).all(|i| (num(at, i) - num(pos, i)).abs() < num(size, i) / 2.0)
                };
                inside[k] += steps.iter().any(|b| within(b)) as usize;
            }
        }
    }
    assert!(inside[0] > 0);
    assert_eq!(inside[1], 0);
}

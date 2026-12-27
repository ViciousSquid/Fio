//! The Procedural Map Generator.

use fio_app::procedural::{create_map, Params, Rules};
use fio_json::{dumps_compact, Value};

fn exists() -> impl FnMut(&str) -> bool {
    let mut assets = fio_sim::assets::Assets::new(&fio_sim::assets::default_project_root());
    move |n| assets.exists(&format!("assets/textures/{n}"))
}

fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v.get(k).unwrap().as_array().unwrap()
}

#[test]
fn settings_are_held_in_range() {
    let of = |text: &str| Params::from_value(Some(&fio_json::parse(text).unwrap())).to_value();
    let same = |a: &Value, b: &Value| assert_eq!(dumps_compact(a), dumps_compact(b));
    let usual = Params::default().to_value();
    // What is no settings at all is the usual ones.
    for text in ["null", "\"text\"", "[1, 2]", "{}"] {
        same(&of(text), &usual);
    }
    let check = |got: &Value, want: &str| {
        for (k, v) in fio_json::parse(want).unwrap().as_object().unwrap().iter() {
            assert_eq!(got.get(k), Some(v), "{k}");
        }
    };
    // Too little, too much, and paths out of the textures.
    let wild = of(
        r#"{"room_count": -5, "min_room": 1000000000, "max_room": "lots", "monster_count": 1e30, "floor_room_count": 99,
            "floor_height": -1, "world_width": 1000000000000, "wall_tex": "../../etc/passwd", "floor_tex": "C:/x.png", "other": 1}"#,
    );
    check(
        &wild,
        r#"{"room_count": 8, "min_room": 320, "max_room": 384, "monster_count": 64, "floor_room_count": 16,
            "floor_height": 16, "world_width": 4096, "wall_tex": "default.png", "floor_tex": "default.png"}"#,
    );
    assert!(wild.get("other").is_none());
    // Numbers written as text, a world of the sizes there are.
    let text = of(r#"{"room_count": "12", "min_room": 300.9, "max_room": 256, "world_width": "1600", "world_height": 1536, "wall_tex": " Dev\\128.jpg "}"#);
    check(&text, r#"{"room_count": 12, "min_room": 300, "max_room": 300, "world_width": 2048, "world_height": 1024, "wall_tex": "Dev/128.jpg"}"#);
}

#[test]
fn the_same_settings_and_seed_make_the_same_map() {
    let p = Params { enable_floors: true, ..Params::default() };
    let make = |seed| dumps_compact(&create_map(&p, seed, Rules::Fixed, exists()));
    assert_eq!(make(7), make(7));
    assert_ne!(make(7), make(8));
    // And one the loader takes whole.
    let map = create_map(&p, 7, Rules::Fixed, exists());
    let w = fio_app::mapview::load_doc(&map).unwrap();
    assert_eq!((w.brushes.len(), w.things.len()), (list(&map, "brushes").len(), list(&map, "things").len()));
}

/// Nothing stands inside a staircase, whose steps are the ground's texture.
#[test]
fn nothing_is_made_inside_the_steps() {
    let num = |v: &Value, i: usize| v.as_array().unwrap()[i].as_f64().unwrap();
    let mut seen = 0;
    for seed in 0..60 {
        let p = Params {
            enable_floors: true,
            floor_room_count: 16,
            random_floor_texture: true,
            monster_count: 20,
            ..Params::default()
        };
        let map = create_map(&p, seed, Rules::Fixed, exists());
        let id = |b: &Value| b.get("id").and_then(Value::as_str).unwrap().to_string();
        let steps: Vec<&Value> = list(&map, "brushes").iter().filter(|b| id(b).contains("_step_")).collect();
        let ground = &list(&map, "brushes")[0];
        let top = |b: &Value| b.get("textures").unwrap().get("top").cloned();
        assert!(steps.iter().all(|b| top(b) == top(ground)));
        seen += steps.len();
        for t in list(&map, "things") {
            let at = t.get("pos").unwrap();
            let within = |b: &Value| {
                let (pos, size) = (b.get("pos").unwrap(), b.get("size").unwrap());
                (0..3).all(|i| (num(at, i) - num(pos, i)).abs() < num(size, i) / 2.0)
            };
            assert!(!steps.iter().any(|b| within(b)), "seed {seed}: {t:?}");
        }
    }
    assert!(seen > 0);
}

/// The owner's rule: whoever starts in a generated level never looks at a
/// wall. Measured as the player sees it: from the spawned player's own eye,
/// along the way they face, to the first brush.
#[test]
fn nobody_starts_facing_a_wall() {
    let num = |v: &Value, i: usize| v.as_array().unwrap()[i].as_f64().unwrap();
    // The distance to the first brush from the start, along `angle`.
    let seen = |map: &Value, angle: f64| {
        let start = &list(map, "things")[0];
        let at = [0, 1, 2].map(|i| num(start.get("pos").unwrap(), i));
        let game = fio_sim::session::game_angle(angle);
        let dir = [game.sin(), 0.0, game.cos()];
        let mut near = f64::INFINITY;
        for b in list(map, "brushes") {
            let (pos, size) = (b.get("pos").unwrap(), b.get("size").unwrap());
            let (mut t0, mut t1) = (0.0f64, f64::INFINITY);
            for i in 0..3 {
                let (lo, hi) = (num(pos, i) - num(size, i) / 2.0 - 1.0 - at[i], num(pos, i) + num(size, i) / 2.0 + 1.0 - at[i]);
                if dir[i].abs() < 1e-9 {
                    if lo > 0.0 || hi < 0.0 {
                        t1 = -1.0;
                    }
                    continue;
                }
                let (a, b) = (lo / dir[i], hi / dir[i]);
                (t0, t1) = (t0.max(a.min(b)), t1.min(a.max(b)));
            }
            if t0 < t1 {
                near = near.min(t0);
            }
        }
        near
    };
    let mut least = f64::INFINITY;
    for seed in 0..150 {
        let side = [1024, 2048, 4096][seed as usize % 3];
        let p = Params {
            world_width: side,
            world_height: side,
            enable_floors: seed % 2 == 0,
            floor_room_count: 16,
            ..Params::default()
        };
        let map = create_map(&p, seed, Rules::Fixed, exists());
        let props = list(&map, "things")[0].get("properties").unwrap();
        let angle = props.get("angle").unwrap().as_f64().unwrap();
        let far = [-10.0, 0.0, 10.0].map(|o| seen(&map, angle + o)).into_iter().fold(f64::INFINITY, f64::min);
        least = least.min(far);
        // No other way is more open.
        for a in 0..36 {
            let a = f64::from(a) * 10.0;
            let other = [-10.0, 0.0, 10.0].map(|o| seen(&map, a + o)).into_iter().fold(f64::INFINITY, f64::min);
            assert!(other <= far + 1e-6, "seed {seed}: {a} sees {other}, {angle} sees {far}");
        }
    }
    assert!(least >= 200.0, "{least}");
}

//! What the frame's stages keep by patches, against what they make of the
//! whole afresh, over random edits: things and brushes moved, changed, made,
//! removed, hidden, parked and brought back, while editing.
#![cfg(debug_assertions)]

use fio_app::models::Models;
use fio_app::scene::Scene;
use fio_app::shadow_maps::{model_caster, CasterBoxes, CasterPool, MODEL_KEY};
use fio_app::sprites::Sprites;
use fio_json::{Map, Value};
use fio_math::DVec3;
use fio_world::store::Parked;
use fio_world::World;

/// A xorshift: the same edits every time.
struct Dice(u64);

impl Dice {
    fn below(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % n.max(1) as u64) as usize
    }
    fn at(&mut self) -> f64 {
        self.below(12_000) as f64 - 6_000.0
    }
}

const KINDS: [&str; 9] = [
    r#"{"type":"light","properties":{"radius":300}}"#,
    r#"{"type":"monster","properties":{"monster_type":"human","alert_icon":2}}"#,
    r#"{"type":"prop","properties":{"render_mode":"model","model_path":"assets/models/Oil_Drum.obj"}}"#,
    r#"{"type":"prop","properties":{"render_mode":"model","model_path":"assets/models/Oil_Drum_Grey.obj"}}"#,
    r#"{"type":"prop","properties":{"render_mode":"billboard","sprite_path":"assets/sprites/pickup.png","collect_enabled":true,"collect_type":"weapon","collect_item":"gun1","collect_lit":true}}"#,
    r#"{"type":"reflectionprobe","properties":{"radius":200}}"#,
    r#"{"type":"effect","properties":{"effect_type":"FIRE"}}"#,
    r#"{"type":"playerstart","properties":{}}"#,
    r#"{"type":"speaker","properties":{}}"#,
];

fn thing(d: &mut Dice, n: usize) -> Map {
    let mut rec = fio_json::parse(KINDS[d.below(KINDS.len())]).unwrap();
    let rec = rec.as_object_mut().unwrap();
    let pos = [d.at(), 40.0, d.at()].map(Value::Float).to_vec();
    rec.insert("pos", Value::Array(pos));
    let props = rec.get_mut("properties").unwrap().as_object_mut().unwrap();
    props.insert("id", Value::Str(format!("t{n}")));
    rec.clone()
}

fn brush(d: &mut Dice, n: usize) -> Map {
    let mut rec = Map::new();
    rec.insert("id", Value::Str(format!("b{n}")));
    let pos = [d.at(), 0.0, d.at()].map(Value::Float).to_vec();
    rec.insert("pos", Value::Array(pos));
    let wide = 32.0 + d.below(60) as f64 * 32.0;
    let size = [wide, 64.0, 64.0].map(Value::Float).to_vec();
    rec.insert("size", Value::Array(size));
    if d.below(4) == 0 {
        rec.insert("is_mover", Value::Bool(true));
    }
    rec
}

fn edit(w: &mut World, d: &mut Dice, n: usize) {
    let t = w.things.handle(d.below(w.things.len()));
    let b = w.brushes.handle(d.below(w.brushes.len()));
    let (tr, br) = (w.things.row(t).unwrap(), w.brushes.row(b).unwrap());
    let to = DVec3::new(d.at(), 40.0, d.at());
    match d.below(16) {
        0..=2 => drop(w.set_thing_pos(t, to)),
        3 => drop(w.set_thing_property(t, "hidden", Value::Bool(d.below(2) == 0))),
        4 => drop(w.set_thing_property(t, "radius", Value::Float(16.0 + d.at().abs()))),
        5 => drop(w.set_thing_property(t, "dead", Value::Bool(d.below(2) == 0))),
        6 => drop(w.set_thing_property(t, "collect_enabled", Value::Bool(d.below(2) == 0))),
        7 => drop(w.set_thing_property(t, "collect_collected", Value::Bool(d.below(2) == 0))),
        8 => {
            let how = [Parked::No, Parked::Light, Parked::Thing][d.below(3)];
            w.park_things([tr], how);
        }
        9 => drop(w.add_thing_record(&thing(d, n))),
        10 => drop(w.remove_thing(t)),
        11 | 12 => {
            let pos = [to.x, 0.0, to.z].map(Value::Float).to_vec();
            w.set_brush_field(b, "pos", Value::Array(pos));
        }
        13 => w.park_brushes([br], d.below(2) == 0),
        14 => drop(w.add_brush(brush(d, n))),
        _ => drop(w.remove_brush(b)),
    }
}

/// A texture for every path, the same whoever asks.
fn texture(path: &str) -> Option<u32> {
    Some(path.bytes().fold(7, |h, b| h * 31 % 9973 + u32::from(b)))
}

#[test]
fn what_is_patched_is_what_is_made_afresh() {
    let mut d = Dice(0x9e37_79b9_7f4a_7c15);
    let mut w = World::default();
    for n in 0..160 {
        w.add_thing_record(&thing(&mut d, n));
        w.add_brush(brush(&mut d, n));
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let mut scene = Scene::new();
    scene.set_editing(true);
    let (mut models, mut again) = (Models::new(&root), Models::new(&root));
    (models.blocking, again.blocking) = (true, true);
    scene.models = Some(models);
    let mut sprites = Sprites::default();
    let (mut brushes, mut boxes) = (CasterPool::default(), CasterBoxes::default());
    let mut props = CasterPool::default();
    let (mut casters_at, mut table_at) = (None, None);
    let mut eye = [0.0, 60.0, 0.0];
    // How much there was to compare, so that the test is not passing on nothing.
    let mut met = [0usize; 5];
    for step in 0..600 {
        for n in 0..d.below(4) {
            edit(&mut w, &mut d, 1000 + step * 4 + n);
        }
        if step % 5 == 0 {
            eye = [d.at(), 60.0, d.at()];
        }
        scene.sync(&mut w, &[]);
        scene.sync_entities(&w, None, eye);

        // The sprites and the models, against new ones off the same table.
        let far = Some([500.0, 3000.0][d.below(2)]);
        (sprites.far, sprites.look) = (far, scene.sprites.look);
        sprites.update(&scene.entities, false, eye, texture);
        let mut fresh = Sprites::default();
        fresh.far = far;
        fresh.update(&scene.entities, false, eye, texture);
        let near = |s: &Sprites| -> Vec<_> {
            let within = |p: [f32; 3]| {
                let d2 = (f64::from(p[0]) - eye[0]).powi(2) + (f64::from(p[2]) - eye[2]).powi(2);
                d2.sqrt() <= far.unwrap()
            };
            s.instances
                .iter()
                .filter(|i| within(i.pos))
                .copied()
                .collect()
        };
        assert_eq!(near(&sprites), near(&fresh), "step {step}");
        // None that shows is left out for being far.
        let mut whole = Sprites::default();
        whole.update(&scene.entities, false, eye, texture);
        assert_eq!(near(&sprites), near(&whole), "step {step}");
        let models = scene.models.as_mut().unwrap();
        models.update(&scene.entities, false, eye, None);
        again.reset();
        again.update(&scene.entities, false, eye, None);
        assert_eq!(models.instances, again.instances, "step {step}");

        scene.check_tables(&w);

        // The shadow casters: pools and boxes patched, against whole ones.
        match casters_at.and_then(|v| scene.caster_changes(v)) {
            Some(slots) => brushes.patch_brushes(slots.iter().map(|&s| (s, scene.caster(s)))),
            None => brushes.sync_brushes(scene.shadow_casters()),
        }
        casters_at = Some(scene.casters_version());
        let of =
            |(s, c): (u32, &std::sync::Arc<fio_app::shadow_maps::Caster>)| (s as u64, c.center);
        brushes.check(scene.shadow_casters().map(of));
        boxes.follow(&scene);
        let sorted = |b: &CasterBoxes| {
            let mut all: Vec<_> = b.boxes.iter().map(|b| format!("{b:?}")).collect();
            all.sort();
            all
        };
        let mut all = CasterBoxes::default();
        all.follow(&scene);
        assert_eq!(sorted(&boxes), sorted(&all), "step {step}");
        let t = &scene.entities;
        match table_at.and_then(|v| t.changes_since(v)) {
            Some(rows) => {
                props.patch_models(rows.iter().map(|&r| (r, model_caster(t, r as usize))))
            }
            None => props.sync_models((0..t.count()).filter_map(|r| model_caster(t, r))),
        }
        table_at = Some(t.version());
        let models_now = (0..t.count()).filter_map(|r| model_caster(t, r));
        props.check(models_now.map(|m| (MODEL_KEY | m.0 as u64, m.1)));
        let n = [
            near(&sprites).len(),
            again.instances.len(),
            brushes.entries.len(),
            props.entries.len(),
            boxes.boxes.len(),
        ];
        met.iter_mut().zip(n).for_each(|(m, n)| *m += n);
        // What a light reaches, against every caster asked.
        let (l, reach) = ([d.at(), 20.0, d.at()], 100.0 + d.below(1500) as f64);
        for pool in [&brushes, &props] {
            let mut every: Vec<u64> = pool
                .entries
                .iter()
                .filter(|(_, e)| match e.model {
                    true => fio_app::shadow_maps::model_in_reach(e.center, l, reach),
                    false => fio_app::shadow_maps::brush_in_reach(e.center, e.half, l, reach),
                })
                .map(|(k, _)| *k)
                .collect();
            every.sort_unstable();
            assert_eq!(pool.in_reach(l, reach), every, "step {step}");
        }
    }
    assert!(met.iter().all(|&n| n > 600), "{met:?}");
}

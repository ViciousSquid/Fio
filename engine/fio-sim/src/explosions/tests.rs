//! Unit tests of the explosions; whole plays with them are recorded in
//! fio-diff (`tests/plays.rs`: `barrels`, `rocket`).
//!
//! Ported from `tests/e2e/test_explosive_barrels.py`,
//! `tests/e2e/test_barrel_wrecks.py` and `tests/engine/test_explosions.py`
//! where they test the runtime's own rules.

use std::path::Path;

use fio_ai::rng::PyRandom;
use fio_json::{Map, Value};
use fio_world::World;

use super::*;
use crate::input::TickInput;
use crate::PlaySession;

fn props(json: &str) -> Map {
    match fio_json::parse(json).unwrap() {
        Value::Object(m) => m,
        _ => unreachable!(),
    }
}

/// A floor, a PlayerStart at the origin facing -z and `things`.
fn level(things: &str) -> World {
    let doc = fio_json::parse(&format!(
        r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[4096,16,4096],"id":"floor"}}],"things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"name":"PlayerStart","primary":true,"angle":90}}}}{things}]}}"#
    ))
    .unwrap();
    World::from_level(&doc).unwrap()
}

/// An explosive Prop without a model (the 64-unit fallback box), saved as
/// Python saves one: a prop_physics (`Prop.__new__`), its type in its
/// properties (what the I/O reads).
fn barrel(name: &str, x: f64, z: f64, extra: &str) -> String {
    format!(
        r#",{{"type":"prop_physics","pos":[{x},0,{z}],"properties":{{"type":"prop_physics","name":"{name}","id":"{name}","explosive":true,"explosive_health":20,"explosion_damage":40,"explosion_radius":200.0,"explosion_force":0.0,"burn_time":0.0,"debris":0,"scorch":false,"io_enabled":true{extra}}}}}"#
    )
}

fn handle(world: &World, name: &str) -> fio_world::Handle {
    let t = &world.things;
    (0..t.len())
        .find(|&r| t.props[r].get("name").and_then(Value::as_str) == Some(name))
        .map(|r| t.handle(r))
        .unwrap()
}

#[test]
fn settings_are_read_as_python_reads_them() {
    // `_flag`: strings by their words, anything else by truth.
    assert!(!flag(Some(&Value::Str(" Off ".into())), true));
    assert!(flag(Some(&Value::Str("yes".into())), false));
    assert!(flag(None, true) && !flag(Some(&Value::Null), false));
    // A blast setting: not finite is its default, past its maximum the maximum.
    let p = props(r#"{"explosion_damage":"inf","explosion_radius":1e9,"explosion_force":-5}"#);
    assert_eq!(blast_settings(&p), (0.0, 4096.0, 0.0));
    assert_eq!(blast_settings(&Map::new()), (0.0, 192.0, 0.0));
    // A barrel's own defaults.
    assert_eq!(number(&Map::new(), "explosion_damage"), 60.0);
    assert_eq!(setting(&props(r#"{"burn_time":-3}"#), "burn_time"), 0.0);
    // `wreck_of`: an older map's `leaves_husk`.
    assert_eq!(wreck_of(&props(r#"{"leaves_husk":true}"#)), "launched");
    assert_eq!(wreck_of(&props(r#"{"leaves_husk":"no"}"#)), "pieces");
    assert_eq!(wreck_of(&props(r#"{"wreck":"husk","leaves_husk":true}"#)), "husk");
    assert_eq!(fuse_of(&props(r#"{"fuse":"slow"}"#)), "damage");
    // `explosion_volume`: a map from before the volume says `silent`.
    assert_eq!(explosion_volume(&props(r#"{"silent":true}"#)), 0.0);
    assert_eq!(explosion_volume(&props(r#"{"explosion_volume":"2"}"#)), 1.0);
    // An EXPLOSION's blast comes from the middle of its fireball.
    assert_eq!(
        blast_centre([1.0, 10.0, 2.0], &props(r#"{"effect_type":"explosion","height":40}"#)),
        [1.0, 30.0, 2.0]
    );
    assert_eq!(blast_centre([1.0, 10.0, 2.0], &props(r#"{"effect_type":"FIRE"}"#)), [1.0, 10.0, 2.0]);
}

#[test]
fn a_turned_barrel_is_hit_where_it_lies() {
    let root = Path::new(".");
    let world = level(&barrel("b", 0.0, -200.0, r#","rotation":[90,0,0]"#));
    let b = handle(&world, "b");
    let mut ex = Explosions::default();
    let (lo, hi) = ex.box_of(&world, root, b);
    // Lying on its side: 64 long along z, low (its height became its depth).
    assert!((hi[2] - lo[2] - 64.0).abs() < 1e-9 && (hi[1] - lo[1] - 64.0).abs() < 1e-9);
    assert!((lo[2] - -200.0).abs() < 1e-9 || (hi[2] - -200.0).abs() < 1e-9);
    // A ray along -z meets its near face; one above it misses.
    let near = hi[2];
    let (h, d) = ex.trace(&world, root, [0.0, 10.0, 0.0], [0.0, 0.0, -1.0], 1000.0).unwrap();
    assert_eq!(h, b);
    assert!((d - (0.0 - near)).abs() < 1e-9);
    assert!(ex.trace(&world, root, [0.0, 100.0, 0.0], [0.0, 0.0, -1.0], 1000.0).is_none());
    // Not within reach.
    assert!(ex.trace(&world, root, [0.0, 10.0, 0.0], [0.0, 0.0, -1.0], 100.0).is_none());
    let c = ex.centre(&world, root, b);
    assert_eq!(ex.point_hit(&world, root, c), Some(b));
    assert_eq!(ex.point_hit(&world, root, [c[0], c[1] + 200.0, c[2]]), None);
}

#[test]
fn the_damage_fuse_catches_late_and_is_hurried() {
    let world = level(&format!(
        "{}{}",
        barrel("d", 0.0, -200.0, r#","burn_time":4.0"#),
        barrel("f", 200.0, -200.0, r#","burn_time":4.0,"fuse":"fixed""#)
    ));
    let (d, f) = (handle(&world, "d"), handle(&world, "f"));
    let mut ex = Explosions::default();
    // Under IGNITE_SHARE of its health: only damage.
    assert!(!ex.damage_prop(&world, d, 10.0, 0.0, 100.0, None));
    assert!(ex.burning.is_empty());
    // 16 of 20: it catches, with (20 - 16) / 5 = 0.8 of its burn left.
    assert!(ex.damage_prop(&world, d, 6.0, 0.0, 100.0, Some(Blame::Player(1))));
    assert_eq!(ex.burning[0].when, 100.0 + 4.0 * 0.8);
    // Each hit takes its share of the health left off the burn.
    ex.damage_prop(&world, d, 2.0, 0.0, 101.0, None);
    assert_eq!(ex.burning[0].when, 100.0 + 4.0 * 0.8 - 4.0 * 2.0 / 5.0);
    // One of its whole health sets it off at once.
    ex.damage_prop(&world, d, 20.0, 0.0, 101.0, None);
    assert_eq!(ex.burning[0].when, 101.0);
    // The blame stays with the player (the hits since blamed no one).
    assert_eq!(ex.blame, vec![(d, Blame::Player(1))]);
    // A fixed fuse catches once its health is gone and is not hurried.
    assert!(!ex.damage_prop(&world, f, 19.0, 0.0, 100.0, None));
    assert!(ex.damage_prop(&world, f, 1.0, 0.0, 100.0, None));
    assert_eq!(ex.burning[1].when, 104.0);
    assert!(ex.damage_prop(&world, f, 50.0, 0.0, 102.0, None));
    assert_eq!(ex.burning[1].when, 104.0);
    assert!(ex.pending.is_empty());
}

#[test]
fn without_a_burn_it_goes_after_its_delay() {
    let world = level(&barrel("b", 0.0, -200.0, ""));
    let b = handle(&world, "b");
    let mut ex = Explosions::default();
    assert!(ex.damage_prop(&world, b, 25.0, 0.15, 10.0, None));
    assert_eq!(ex.pending, vec![(10.15, b)]);
    // Waiting already: nothing more.
    assert!(ex.damage_prop(&world, b, 25.0, 0.0, 10.0, None));
    assert_eq!(ex.pending.len(), 1);
}

/// With `explosive_respawn` it is back after so many seconds, whole, to blow
/// up again; not while somebody stands in its place; and a saved game knows
/// how long it has to wait. `Respawn` brings one back that would not come.
#[test]
fn a_barrel_that_blew_up_comes_back() {
    let mut world = level(&format!(
        "{}{}",
        barrel("b1", 0.0, -900.0, r#","explosive_respawn":2"#),
        barrel("b2", 700.0, 700.0, "")
    ));
    let mut s = PlaySession::start(&mut world).unwrap();
    let (b1, b2) = (handle(&world, "b1"), handle(&world, "b2"));
    let ticks = |s: &mut PlaySession, w: &mut World, n: usize| (0..n).for_each(|_| s.step(w, &TickInput::default()));
    let hidden = |w: &World, h| w.things.hidden(w.things.row(h).unwrap());
    ticks(&mut s, &mut world, 1);
    for time in 0..2 {
        s.fire_input(&mut world, "b1", "Damage", "30");
        ticks(&mut s, &mut world, 2);
        assert!(s.explosions.is_exploded(b1) && hidden(&world, b1), "{time}");
        ticks(&mut s, &mut world, 110);
        assert!(s.explosions.is_exploded(b1));
        if time == 1 {
            // (The first player stands there until later.)
            let at = world.things.pos[world.things.row(b1).unwrap()];
            s.players[0].body.pos = fio_math::Vec3::new(at.x as f32, at.y as f32, at.z as f32);
            ticks(&mut s, &mut world, 60);
            assert!(s.explosions.is_exploded(b1));
            s.players[0].body.pos.x = 600.0;
            ticks(&mut s, &mut world, 40);
        } else {
            ticks(&mut s, &mut world, 15);
        }
        assert!(!s.explosions.is_exploded(b1) && !hidden(&world, b1), "{time}");
    }
    s.fire_input(&mut world, "b2", "Damage", "30");
    ticks(&mut s, &mut world, 600);
    assert!(s.explosions.is_exploded(b2));
    s.fire_input(&mut world, "b2", "Respawn", "");
    ticks(&mut s, &mut world, 3);
    assert!(!s.explosions.is_exploded(b2) && !hidden(&world, b2));
    s.fire_input(&mut world, "b1", "Damage", "30");
    ticks(&mut s, &mut world, 30);
    let saved = s.explosions.capture(&world, s.clock);
    let left = saved.get("coming").and_then(|c| c.as_object()).and_then(|c| c.iter().next()?.1.as_f64());
    assert!(left.is_some_and(|l| (1.4..1.6).contains(&l)), "{left:?}");
}

#[test]
fn the_damage_input_blows_a_barrel_up_and_stop_puts_it_back() {
    let mut world = level(&format!(
        "{}{}",
        barrel("b1", 0.0, -150.0, ""),
        barrel("b2", 100.0, -150.0, "")
    ));
    let mut s = PlaySession::start(&mut world).unwrap();
    s.explosions.outputs = Some(Vec::new());
    let things = world.things.len();
    s.step(&mut world, &TickInput::default());
    s.fire_input(&mut world, "b1", "Damage", "30");
    // Due at once: it goes in the next tick's `update`.
    let (b1, b2) = (handle(&world, "b1"), handle(&world, "b2"));
    assert_eq!(s.explosions.pending, vec![(s.clock, b1)]);
    s.step(&mut world, &TickInput::default());
    // Hidden, its fireball spawned and exploding, the neighbour waiting its
    // CHAIN_DELAY; the player 150 away took the blast.
    assert!(s.explosions.is_exploded(b1));
    let p = &world.things.props[world.things.row(b1).unwrap()];
    assert_eq!(p.get("hidden"), Some(&Value::Bool(true)));
    assert_eq!(s.explosions.pending.len(), 1);
    assert_eq!(s.explosions.pending[0].1, b2);
    assert_eq!(s.player_health(), 60.0);
    assert_eq!(world.things.len(), things + 1);
    let fire = handle(&world, "b1_explosion");
    assert_eq!(s.explosions.effects.row(fire).unwrap().family, effects::FAMILY_EXPLOSION);
    assert_eq!(s.explosions.shake.shakes.len(), 1);
    assert_eq!(
        s.monsters.combat.noise.events.last().map(|e| e.source.as_str()),
        Some("explosion")
    );
    let outputs: Vec<_> = s.explosions.outputs.as_ref().unwrap().iter().map(|o| (o.0.as_str(), o.1)).collect();
    assert_eq!(outputs, [("b1", "OnExplode"), ("b1_explosion", "OnExplode")]);
    // CHAIN_DELAY later the second goes.
    for _ in 0..10 {
        s.step(&mut world, &TickInput::default());
    }
    assert!(s.explosions.is_exploded(b2));
    assert_eq!(s.player_health(), 20.0);
    // Its fireball plays its lifetime and returns.
    for _ in 0..60 {
        s.step(&mut world, &TickInput::default());
    }
    assert!(!s.explosions.effects.has_returns());
    s.stop(&mut world);
    assert_eq!(world.things.len(), things);
    let p = &world.things.props[world.things.row(b1).unwrap()];
    assert_eq!(p.get("hidden"), None);
}

#[test]
fn a_burning_barrel_scalds_and_its_fire_goes_with_it() {
    let mut world = level(&barrel("b", 0.0, -12.0, r#","burn_time":1.0"#));
    let mut s = PlaySession::start(&mut world).unwrap();
    s.step(&mut world, &TickInput::default());
    s.fire_input(&mut world, "b", "Damage", "16");
    let b = handle(&world, "b");
    let fire = s.explosions.burning[0].fire.unwrap();
    // On its top: 64 high, the flame's foot BURN_FIRE_SINK into it.
    let at = world.things.pos[world.things.row(fire).unwrap()];
    assert_eq!(at.y, 64.0 + 40.0 - 10.0);
    assert!(matches!(&s.gameplay.state.sounds[0], crate::sounds::SoundRequest::Play(p) if p.looping));
    // One pulse after it catches the flame burns the player standing in it.
    for _ in 0..40 {
        s.step(&mut world, &TickInput::default());
    }
    assert_eq!(s.player_health(), 95.0);
    for _ in 0..60 {
        s.step(&mut world, &TickInput::default());
    }
    assert!(s.explosions.is_exploded(b));
    assert!(world.things.row(fire).is_none(), "the fire is put out");
    assert!(s
        .gameplay
        .state
        .sounds
        .iter()
        .any(|x| *x == crate::sounds::SoundRequest::Stop(crate::sounds::Owner::Fire(b))));
    s.stop(&mut world);
}

#[test]
fn a_saved_game_keeps_the_barrels_by_id() {
    let mut world = level(&format!(
        "{}{}",
        barrel("a", 0.0, -400.0, r#","burn_time":2.0"#),
        barrel("c", 400.0, -400.0, "")
    ));
    let mut s = PlaySession::start(&mut world).unwrap();
    s.step(&mut world, &TickInput::default());
    s.fire_input(&mut world, "a", "Damage", "16");
    s.fire_input(&mut world, "c", "Damage", "5");
    let now = s.clock;
    let saved = s.explosions.capture(&world, now);
    let burning = saved.get("burning").unwrap().get("a").unwrap().as_f64().unwrap();
    // The fuse left: the damage fuse's 80 % of its burn, less no time.
    assert!((burning - 2.0 * 0.8).abs() < 1e-9);
    assert_eq!(saved.get("damage").unwrap().get("c").unwrap().as_f64(), Some(5.0));
    assert_eq!(saved.get("damage").unwrap().get("a").unwrap().as_f64(), Some(16.0));
    s.stop(&mut world);
}

#[test]
fn the_effect_store_draws_as_python_does() {
    // One draw per Effect at Play start, in thing order; a trigger of a new
    // row one more; a finished explosion's `set_type` one more.
    let world = level(
        r#",{"type":"effect","pos":[0,40,-100],"properties":{"name":"e1","effect_type":"FIRE","lifetime":0.5}},{"type":"effect","pos":[0,40,-300],"properties":{"name":"e2","effect_type":"EXPLOSION"}}"#,
    );
    let mut rng = PyRandom::new(1234);
    let mut reference = PyRandom::new(1234);
    let mut store = EffectStore::default();
    store.begin_session(&world, &mut rng);
    let e1 = handle(&world, "e1");
    assert_eq!(store.row(e1).unwrap().phase, reference.random() as f32);
    reference.random();
    assert!(store.row(e1).unwrap().active);
    assert!(!store.row(handle(&world, "e2")).unwrap().active);
    store.trigger_explosion(&world, e1, 10.0, Some("FIRE"), &mut rng);
    assert_eq!(store.return_of(e1), Some(("FIRE", 10.0 + 0.5f32 as f64)));
    assert!(store.finish_explosions(&world, 10.4, &mut rng).is_empty());
    let done = store.finish_explosions(&world, 10.5, &mut rng);
    assert_eq!(done, vec![(e1, "FIRE".to_string())]);
    reference.random();
    assert_eq!(rng.random(), reference.random());
}

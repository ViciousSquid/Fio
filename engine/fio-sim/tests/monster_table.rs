//! What the monsters' standing table must not forget: a monster that walks
//! into a gravity volume, one that is parked, and the ground under a dead one.

use fio_sim::session::PlaySession;
use fio_world::{Handle, World};

fn play(brushes: &str, things: &str) -> (World, PlaySession) {
    let doc = format!(
        r#"{{"version":5,"brushes":[
            {{"id":"floor","pos":[0,-8,0],"size":[8192,16,8192]}}{brushes}],
          "things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"id":"start","primary":true}}}}{things}]}}"#
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let s = PlaySession::start(&mut w).unwrap();
    (w, s)
}
fn named(w: &World, id: &str) -> Handle {
    let r = (0..w.things.len()).find(|&r| &*w.things.ids[r] == id);
    w.things.handle(r.unwrap())
}

/// A monster that walks, of its own, from another cell into a gravity volume
/// that pulls up is taken by it.
#[test]
fn a_monster_that_walks_into_a_gravity_volume_is_pulled_by_it() {
    let (mut w, mut s) = play(
        r#",{"id":"up","pos":[0,1000,-250],"size":[1000,2000,300],"is_gravity_volume":true,"gravity_direction":"up"}"#,
        r#",{"type":"monster","pos":[0,96,-900],"properties":{"id":"m","awake":true,"sprite_height":192}}"#,
    );
    let m = named(&w, "m");
    let mut best = [f64::MIN; 2];
    for _ in 0..1200 {
        s.players[0].vitals.health = 100.0;
        s.tick_on(&mut w);
        let p = w.things.pos[w.things.row(m).unwrap()];
        best = [best[0].max(p.y), best[1].max(p.z)];
    }
    assert!(best[1] > -390.0, "it walked in: {best:?}");
    assert!(best[0] > 300.0, "and was pulled up: {best:?}");
}

/// A monster shut in tries to reach the player and gets stuck; the player goes
/// far off, where another chases them. The one shut in is parked: that it was
/// stuck is forgotten, as before the table stood.
#[test]
fn a_parked_monster_is_not_remembered_as_stuck() {
    let doc = r#"{"version":5,"brushes":[
        {"id":"floor","pos":[0,-8,0],"size":[40000,16,40000]},
        {"id":"n","pos":[0,200,-680],"size":[240,400,16]},{"id":"s","pos":[0,200,-520],"size":[240,400,16]},
        {"id":"w","pos":[-100,200,-600],"size":[16,400,240]},{"id":"e","pos":[100,200,-600],"size":[16,400,240]}],
      "things":[{"type":"playerstart","pos":[0,48,0],"properties":{"id":"start","primary":true}},
        {"type":"bigworldsettings","pos":[0,0,0],"properties":{"id":"bw","enabled":true}},
        {"type":"monster","pos":[0,96,-600],"properties":{"id":"shut_in","awake":true,"sprite_height":192}},
        {"type":"monster","pos":[15000,96,14200],"properties":{"id":"free","awake":true,"sprite_height":192}}]}"#;
    let mut w = World::from_level(&fio_json::parse(doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    let stuck = |s: &mut PlaySession, w: &World| {
        let save = fio_json::dumps_compact(&fio_json::Value::Object(s.capture_save(w, "m", "now")));
        save.split("\"chase_stuck\":{")
            .nth(1)
            .map(|t| t.split('}').next().unwrap().to_string())
    };
    let go = |s: &mut PlaySession, w: &mut World, n| {
        for _ in 0..n {
            s.players[0].vitals.health = 100.0;
            s.tick_on(w);
        }
    };
    go(&mut s, &mut w, 90);
    let before = stuck(&mut s, &w);
    assert!(
        before.as_ref().is_some_and(|t| t.contains("shut_in")),
        "it got stuck: {before:?}"
    );
    s.players[0].body.pos = fio_math::Vec3::new(15000.0, 48.0, 15000.0);
    go(&mut s, &mut w, 60);
    let r = (0..w.things.len())
        .find(|&r| &*w.things.ids[r] == "shut_in")
        .unwrap();
    assert!(w.things.is_parked(r), "and was parked");
    let after = stuck(&mut s, &w).unwrap_or_default();
    assert!(!after.contains("shut_in"), "{after}");
}

/// A dead monster on a block that is hidden, by an input or by its record:
/// how high it lies before and after.
fn height_after(how: &str) -> (f64, f64) {
    let more: String = (0..40)
        .map(|i| {
            format!(
                r#",{{"id":"x{i}","pos":[{},8,3000],"size":[16,16,16]}}"#,
                i * 64
            )
        })
        .collect();
    let doc = format!(
        r#"{{"version":5,"brushes":[
        {{"id":"floor","pos":[0,-8,0],"size":[8192,16,8192]}},
        {{"id":"block","name":"block","pos":[0,100,-900],"size":[256,200,256]}}{more}],
      "things":[{{"type":"playerstart","pos":[0,48,-300],"properties":{{"id":"start","primary":true}}}},
        {{"type":"monster","pos":[0,300,-900],"properties":{{"id":"m","name":"m","awake":true,"sprite_height":192}}}}]}}"#
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    let at = |w: &World| {
        let r = (0..w.things.len())
            .find(|&r| &*w.things.ids[r] == "m")
            .unwrap();
        w.things.pos[r].y
    };
    let go = |s: &mut PlaySession, w: &mut World, n| {
        for _ in 0..n {
            s.players[0].vitals.health = 100.0;
            s.tick_on(w)
        }
    };
    go(&mut s, &mut w, 20);
    let fio_world::ObjectRef::Thing(m) = w.lookup_id("m").unwrap() else {
        panic!()
    };
    w.set_thing_property(m, "dead", fio_json::Value::Bool(true));
    // (The first change files the whole grid; from then on it is mended in place.)
    let fio_world::ObjectRef::Brush(other) = w.lookup_id("x0").unwrap() else {
        panic!()
    };
    w.set_brush_field(other, "hidden", fio_json::Value::Bool(true));
    go(&mut s, &mut w, 120);
    let before = at(&w);
    let fio_world::ObjectRef::Brush(b) = w.lookup_id("block").unwrap() else {
        panic!()
    };
    match how {
        "input" => s.fire_input(&mut w, "block", "Hide", ""),
        _ => assert!(w.set_brush_field(b, "hidden", fio_json::Value::Bool(true))),
    }
    go(&mut s, &mut w, 240);
    (before, at(&w))
}

#[test]
fn who_lay_dead_on_a_hidden_block_falls() {
    let (before, after) = height_after("input");
    assert!(before > 250.0 && after < 110.0, "{before} {after}");
}

#[test]
fn who_lay_dead_on_a_block_hidden_by_its_record_falls() {
    let (before, after) = height_after("record");
    assert!(before > 250.0 && after < 110.0, "{before} {after}");
}

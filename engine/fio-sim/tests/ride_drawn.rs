use fio_physics::MoverRuntime;
use fio_sim::session::{Held, PlaySession};
use fio_world::{ObjectRef, World};

/// A crate that sleeps (or is woken) on a lift is drawn on it in every frame,
/// not only at each tick.
fn slides(awake: bool, way: &str) -> f64 {
    let doc = format!(
        r#"{{"version":5,"mass_unit":"kg","brushes":[
        {{"id":"floor","pos":[0,-8,0],"size":[4096,16,4096]}},
        {{"id":"lift","name":"lift","pos":[300,40,0],"size":[128,16,128],"is_mover":true,"distance":900,"speed":120,"direction":{way}}}],
      "things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"id":"start","primary":true}}}},
        {{"type":"prop_physics","pos":[300,56,0],"properties":{{"id":"c","name":"c","model_path":"m.obj","mass":20,"physics_enabled":true,"no_collision":false,"collision_size":[16,16,16]}}}}]}}"#
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    for _ in 0..120 {
        s.tick(&mut w, Held::default());
    }
    s.fire_input(&mut w, "lift", "Open", "");
    let Some(ObjectRef::Brush(lift)) = w.lookup_id("lift") else {
        panic!()
    };
    let Some(ObjectRef::Thing(c)) = w.lookup_id("c") else {
        panic!()
    };
    if awake {
        s.props.soma.wake(0, Some([0.0, 0.0, 0.0]));
    }
    let (mut worst, mut first): (f64, Option<[f64; 3]>) = (0.0, None);
    for frame in 0..900 {
        s.advance(&mut w, 1.0 / 144.0, Held::default());
        s.place_things(&w);
        let at = s
            .drawn_runtime()
            .runtime(lift)
            .map_or([300.0, 40.0, 0.0], |r| r.centre);
        let now = w.things.pos[w.things.row(c).unwrap()].to_array();
        let drawn = s.motion.thing(c).map_or(now, |d| d.at);
        let off: [f64; 3] = std::array::from_fn(|k| drawn[k] - at[k]);
        // (Once it goes at its full speed.)
        if frame > 200 {
            let f = *first.get_or_insert(off);
            worst = (0..3).map(|k| (off[k] - f[k]).abs()).fold(worst, f64::max);
        }
    }
    assert!(s.gameplay.state.movers.position_of(lift).unwrap() != [300.0, 40.0, 0.0]);
    worst
}

#[test]
fn a_crate_on_a_lift_is_drawn_on_it() {
    for awake in [false, true] {
        for way in ["[0,1,0]", "[1,0,0]"] {
            let off = slides(awake, way);
            println!("awake {awake} {way}: slides {off:.3}");
            assert!(off < 0.6, "awake {awake}, {way}: {off}");
        }
    }
}

//! What a tick and a frame cost with none, 50 and 650 things on their way, in
//! four hundred furnished rooms at rest (DATA_LAYOUT.md, "Drawn between
//! ticks"), frames at 144 Hz over ticks at 60:
//!
//! `cargo test --release -p fio-app --test moving_cost -- --ignored --nocapture`

use std::time::Instant;

use fio_app::scene::Scene;
use fio_physics::MoverRuntime;
use fio_sim::session::{Held, PlaySession};
use fio_world::World;

/// 500 drums that float, 100 monsters with somewhere to go and 50 lifts,
/// each lift with a lamp and a stain on it, among what stands still.
fn map() -> World {
    let mut brushes = vec![r#"{"id":"floor","pos":[0,-8,0],"size":[65536,16,65536]}"#.to_string()];
    let mut things = vec![
        r#"{"type":"playerstart","pos":[0,48,0],"properties":{"id":"start","name":"start","primary":true}}"#.to_string(),
        r#"{"type":"path_node","pos":[20000,96,3000],"properties":{"id":"far","name":"far"}}"#.into(),
    ];
    let mut thing = |kind: &str, id: String, at: [i32; 3], more: &str| {
        things.push(format!(
            r#"{{"type":"{kind}","pos":{at:?},"properties":{{"id":"{id}","name":"{id}"{more}}}}}"#
        ));
    };
    let drum = r#","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","collision_size":[32,48,32]"#;
    for i in 0..400 {
        let (x, z) = (i % 20 * 700 - 7000, i / 20 * 700 + 12000);
        for (what, dx, more) in [
            ("wall", 0, ""),
            ("door", 100, r#","is_door":true"#),
            ("glass", 200, r#","shader":"Glass","is_door":true"#),
            ("tube", 300, r#","shader":"Glow","emissive":true"#),
        ] {
            brushes.push(format!(r#"{{"id":"{what}{i}","name":"{what}{i}","pos":[{},64,{z}],"size":[64,128,16]{more}}}"#, x + dx));
        }
        thing("light", format!("lamp{i}"), [x, 80, z], r#","radius":300"#);
        thing("prop", format!("stand{i}"), [x + 50, 24, z + 60], drum);
        let key = r#","render_mode":"billboard","sprite_path":"assets/sprites/bluekey.png","collect_enabled":true,"collect_type":"key""#;
        thing("prop_physics", format!("key{i}"), [x + 90, 24, z + 60], key);
        let stain = r#","texture":"staindecal02.png","width":64.0,"height":64.0,"depth":8.0"#;
        thing("decal", format!("stain{i}"), [x, 1, z + 90], stain);
    }
    let loose = format!(r#"{drum},"physics_enabled":true,"no_collision":false,"gravity":false"#);
    for i in 0..500 {
        let at = [i % 25 * 60, 300 + i / 25 * 60, -900];
        thing("prop_physics", format!("drum{i}"), at, &loose);
    }
    let walker = r#","wake_on_sight":false,"non_hostile":true,"patrol":true,"patrol_target":"far","sprite_width":128,"sprite_height":192"#;
    for i in 0..100 {
        let at = [i % 10 * 200, 96, 900 + i / 10 * 200];
        // (Those the smaller case leaves standing have nowhere to go.)
        let more = if i < MONSTERS.with(|m| m.get()) {
            walker
        } else {
            &walker[..walker.find(",\"patrol\"").unwrap()]
        };
        thing("monster", format!("walker{i}"), at, more);
    }
    for i in 0..50 {
        let (x, on) = (i * 200, format!(r#","parent_mover":"lift{i}""#));
        brushes.push(format!(r#"{{"id":"lift{i}","name":"lift{i}","pos":[{x},40,-3000],"size":[128,16,128],"is_mover":true,"distance":0,"is_door":true,"door_speed":120,"door_distance":4000,"door_direction":"up"}}"#));
        thing(
            "light",
            format!("on{i}"),
            [x, 80, -3000],
            &format!(r#","radius":100{on}"#),
        );
        let stain =
            format!(r#","texture":"staindecal02.png","width":64.0,"height":64.0,"depth":8.0{on}"#);
        thing("decal", format!("in{i}"), [x, 48, -3000], &stain);
    }
    let doc = format!(
        r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#,
        brushes.join(","),
        things.join(",")
    );
    World::from_level(&fio_json::parse(&doc).unwrap()).unwrap()
}

thread_local! {
    static MONSTERS: std::cell::Cell<i32> = const { std::cell::Cell::new(0) };
}

fn place(s: &mut PlaySession, w: &World) {
    s.place_things(w);
}

fn drawn(s: &PlaySession) -> impl MoverRuntime + '_ {
    s.drawn_runtime()
}

fn on_their_way(s: &PlaySession) -> usize {
    s.motion.len()
}

#[test]
#[ignore]
fn a_tick_and_a_frame_with_what_moves() {
    let root = fio_sim::assets::default_project_root();
    println!("mean us, 2880 frames at 144 Hz");
    println!(
        "{:>6} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8} {:>9}",
        "moving",
        "a tick",
        "motion",
        "place",
        "sync",
        "poses",
        "entities",
        "effects",
        "glows",
        "a frame"
    );
    for (drums, walkers, lifts) in [(0, 0, 0), (40, 6, 4), (500, 100, 50)] {
        MONSTERS.with(|m| m.set(walkers));
        let mut w = map();
        let mut s = PlaySession::start(&mut w).unwrap();
        let mut scene = Scene::new();
        let mut models = fio_app::models::Models::new(&root);
        models.blocking = true;
        scene.textures = Some(fio_app::textures::Textures::new(&root));
        scene.models = Some(models);
        scene.set_prefs(true, true);
        for i in 0..lifts {
            s.fire_input(&mut w, &format!("lift{i}"), "Open", "");
        }
        for row in 0..drums {
            s.props.soma.wake(row, Some([40.0, 0.0, 0.0]));
        }
        let (mut spent, mut moving, mut ticks) = ([0.0f64; 7], 0, 0);
        fio_prof::set_enabled(true);
        for frame in 0..3024 {
            if frame == 144 {
                scene.textures.as_mut().unwrap().wait();
                (spent, moving, ticks) = ([0.0; 7], 0, s.ticks);
                let _ = fio_prof::take();
            }
            let mut from = Instant::now();
            let mut lap = |k: usize| {
                spent[k] += from.elapsed().as_secs_f64() * 1e6;
                from = Instant::now();
            };
            s.advance(&mut w, 1.0 / 144.0, Held::default());
            lap(0);
            place(&mut s, &w);
            lap(1);
            scene.sync(&mut w, &[]);
            lap(2);
            let runtime = drawn(&s);
            let runtime = Some(&runtime as &dyn MoverRuntime);
            scene.sync_brush_poses(&w, runtime);
            lap(3);
            scene.sync_entities(&w, Some(&s), [0.0, 64.0, 0.0]);
            lap(4);
            scene.sync_effects(&w, Some(&s), [0.0, 64.0, 0.0]);
            lap(5);
            scene.aux_lights.sync(&root, &mut w, runtime, &[], 0, 0.0);
            lap(6);
            moving += on_their_way(&s);
        }
        let motion: u64 = fio_prof::take()
            .into_iter()
            .flat_map(|t| t.spans)
            .filter(|s| s.name == "motion")
            .map(|s| s.end_ns - s.start_ns)
            .sum();
        fio_prof::set_enabled(false);
        let (frames, ticks) = (2880.0, (s.ticks - ticks) as f64);
        let each = spent.map(|v| v / frames);
        println!(
            "{:>6} {:>8.1} {:>8.2} {:>8.2} {:>8.2} {:>8.2} {:>8.1} {:>8.2} {:>8.2} {:>9.1}",
            moving / 2880,
            spent[0] / ticks,
            motion as f64 * 1e-3 / ticks,
            each[1],
            each[2],
            each[3],
            each[4],
            each[5],
            each[6],
            each[1..].iter().sum::<f64>()
        );
        s.stop(&mut w);
    }
}

//! What each pass is given of the things that move, frame by frame, is where
//! `fio_sim::motion` draws them: uneven frames at 144 Hz over ticks at 60, and
//! each frame's step is the thing's speed times the frame's time.

use fio_app::mapview::Vertex;
use fio_app::scene::Scene;
use fio_physics::MoverRuntime;
use fio_sim::session::{Held, PlaySession};
use fio_world::{Handle, World};

fn thing(w: &World, id: &str) -> Handle {
    let r = (0..w.things.len()).find(|&r| &*w.things.ids[r] == id);
    w.things.handle(r.unwrap_or_else(|| panic!("no {id}")))
}

fn brush(id: &str, x: f64, more: &str) -> String {
    format!(
        r#"{{"id":"{id}","name":"{id}","pos":[{x},40,0],"size":[128,16,128],"is_mover":true,"distance":0,"is_door":true,"door_speed":120,"door_distance":4000,"door_direction":"up"{more}}}"#
    )
}

/// The lowest y of a brush's drawn triangles, and of its shadow's.
fn lowest(v: impl Iterator<Item = f32>) -> f64 {
    f64::from(v.fold(f32::MAX, f32::min))
}

#[test]
fn every_pass_draws_a_moving_thing_at_the_frames_moment() {
    let root = fio_sim::assets::default_project_root();
    let portal = |name: &str, to: &str, at: &str, more: &str| {
        format!(
            r#"{{"type":"portal","pos":{at},"properties":{{"id":"{name}","name":"{name}","portal_target":"{to}","width":64,"height":64,"active":true{more}}}}}"#
        )
    };
    let on = r#","parent_mover":"lift""#;
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"id":"floor","pos":[0,-8,0],"size":[8192,16,8192]}},{},{},{}],"things":[
        {{"type":"playerstart","pos":[0,48,0],"properties":{{"id":"start","primary":true}}}},
        {{"type":"light","pos":[600,80,0],"properties":{{"id":"lamp","name":"lamp"{on}}}}},
        {{"type":"decal","pos":[600,48,0],"properties":{{"id":"mark","name":"mark","texture":"Banner01.png","pitch":-90{on}}}}},
        {},{},
        {{"type":"prop_physics","pos":[0,400,-300],"properties":{{"id":"drum","name":"drum","model_path":"assets/models/Oil_Drum.obj","collision_size":[32,48,32],"physics_enabled":true,"no_collision":false,"gravity":false,"linear_damping":0.0,"explosive":true,"explosive_health":20,"burn_time":60}}}}]}}"#,
        brush("lift", 600.0, ""),
        brush("pane", 900.0, r#","shader":"Glass""#),
        brush("glow", 1200.0, r#","shader":"Glow","emissive":true"#),
        portal("near", "far", "[600,100,0]", on),
        portal("far", "near", "[-600,100,0]", ""),
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    let mut scene = Scene::new();
    scene.textures = Some(fio_app::textures::Textures::new(&root));
    for id in ["lift", "pane", "glow"] {
        s.fire_input(&mut w, id, "Open", "");
    }
    s.props.soma.wake(0, Some([0.0, 120.0, 0.0]));
    let drum = thing(&w, "drum");
    s.hurt_prop(
        &mut w,
        drum,
        15,
        fio_ai::blow::Blow::new("bullet", fio_ai::blow::By::Nobody),
    );
    let shots = &mut s.monsters.combat.projectiles;
    shots.add([0.0, 900.0, 0.0], [0.0, 120.0, 0.0], 5, 1.0, 60.0);
    for _ in 0..30 {
        s.tick(&mut w, Held::default());
    }
    let burning = s.explosions.burning.iter().any(|b| b.fire.is_some());
    assert!(burning, "the drum is on fire");

    let (lamp, mark) = (thing(&w, "lamp"), thing(&w, "mark"));
    let (mut last, mut seed) = (Vec::<(&str, f64)>::new(), 9u32);
    for frame in 0..160 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let dt = (1.0 + (f64::from(seed >> 24) / 256.0 - 0.5) * 0.25) / 144.0;
        s.advance(&mut w, dt, Held::default());
        s.place_things(&w);
        scene.sync(&mut w, &[]);
        let runtime = s.drawn_runtime();
        scene.sync_brush_poses(&w, Some(&runtime as &dyn MoverRuntime));
        scene.aux_lights.sync(
            &root,
            &mut w,
            Some(&runtime as &dyn MoverRuntime),
            &[],
            0,
            0.0,
        );
        scene.sync_portals(&w, Some(&s));
        scene.sync_entities(&w, Some(&s), [0.0; 3]);
        scene.sync_effects(&w, Some(&s), [0.0; 3]);

        let slot = w.brushes.handle(1).slot;
        let tris: &[Vertex] = &scene.pools.tris.data;
        let near = |v: &&Vertex| v[1] > 30.0 && (v[0] - 600.0).abs() < 65.0;
        let shadow = scene.shadow_casters().find(|c| c.0 == slot).unwrap().1;
        let pane = scene.see_through.glass.values().next().unwrap();
        let glow = scene
            .aux_lights
            .rows
            .first()
            .map_or(f64::NAN, |r| f64::from(r[1]));
        let light = scene.lights[lamp.slot as usize].unwrap();
        let shot = scene
            .sprites
            .play
            .first()
            .map_or(f64::NAN, |i| f64::from(i.pos[1]));
        let row = w.things.row(mark).unwrap();
        let now = vec![
            ("brush", lowest(tris.iter().filter(near).map(|v| v[1]))),
            ("its shadow", f64::from(shadow.lo[1])),
            ("glass", pane.centre[1]),
            ("glow's light", glow),
            ("light", f64::from(light[1])),
            ("light's middle", f64::from(light[9])),
            ("decal", f64::from(scene.placed.rows[0].model[13])),
            ("decal's row", scene.entities.pos(row)[1]),
            ("portal", scene.portals[0].pos[1]),
            ("prop", scene.entities.pos(w.things.row(drum).unwrap())[1]),
            ("its fire", f64::from(scene.effects.fires[0].pos[1])),
            ("projectile", shot),
        ];
        for ((what, a), (_, b)) in last.iter().zip(&now).filter(|_| frame > 4) {
            let off = ((b - a) - 120.0 * dt).abs() / 2.0;
            assert!(
                off < 0.02,
                "{what}, frame {frame}: {a} to {b} in {dt} ({off} ticks off)"
            );
        }
        last = now;
    }

    // All stopped: each where the tick has it, and nothing to do for anyone.
    for id in ["lift", "pane", "glow"] {
        s.fire_input(&mut w, id, "Stop", "");
    }
    for h in 1..4 {
        let h = w.brushes.handle(h);
        if let Some(r) = s.gameplay.state.movers.door_row(h) {
            s.gameplay
                .state
                .movers
                .set_door_code(r, fio_sim::movers::STOPPED);
        }
    }
    s.props.soma.wake(0, Some([0.0; 3]));
    let mut versions = Vec::new();
    for _ in 0..30 {
        s.advance(&mut w, 1.0 / 144.0, Held::default());
        s.place_things(&w);
        scene.sync(&mut w, &[]);
        let runtime = s.drawn_runtime();
        scene.sync_brush_poses(&w, Some(&runtime as &dyn MoverRuntime));
        scene.sync_portals(&w, Some(&s));
        scene.sync_entities(&w, Some(&s), [0.0; 3]);
        versions.push((
            scene.generation,
            scene.lights_version,
            scene.placed.version,
            scene.portals_version,
        ));
    }
    assert!(s.motion.on() && s.motion.is_empty());
    assert!(
        versions[20..].iter().all(|v| *v == versions[20]),
        "{versions:?}"
    );
    let at = |h| w.things.pos[w.things.row(h).unwrap()].y;
    assert_eq!(
        f64::from(scene.lights[lamp.slot as usize].unwrap()[1]),
        f64::from(at(lamp) as f32)
    );
    assert_eq!(scene.placed.rows[0].model[13], at(mark) as f32);
}

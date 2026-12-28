//! What each pass is given of the things that move, frame by frame, is where
//! `fio_sim::motion` draws them: uneven frames at 144 Hz over ticks at 60, and
//! each frame's step is the thing's speed times the frame's time.

use fio_app::gui_screens::GuiScreens;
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
        let tris: Vec<Vertex> = scene.triangles().into_iter().flatten().collect();
        let near = |v: &&Vertex| v[1] > 30.0 && (v[0] - 600.0).abs() < 65.0;
        let shadow = scene.shadow_casters().find(|c| c.0 == slot).unwrap().1;
        let pane = scene.see_through.glass.values().next().unwrap();
        let glow = scene
            .aux_lights
            .rows
            .first()
            .map_or(f64::NAN, |r| f64::from(r[1]));
        let light = scene.lights.get(lamp.slot).unwrap().row;
        let shot = scene
            .sprites
            .loose()
            .first()
            .map_or(f64::NAN, |i| f64::from(i.pos[1]));
        let drawn = |h| scene.entities.pos(scene.entities.row(h).unwrap())[1];
        let now = vec![
            ("brush", lowest(tris.iter().filter(near).map(|v| v[1]))),
            ("its shadow", f64::from(shadow.lo[1])),
            ("glass", pane.centre[1]),
            ("glow's light", glow),
            ("light", f64::from(light[1])),
            ("light's middle", f64::from(light[9])),
            ("decal", f64::from(scene.placed.rows[0].model[13])),
            ("decal's row", drawn(mark)),
            ("portal", scene.portals[0].pos[1]),
            ("prop", drawn(drum)),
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
        f64::from(scene.lights.get(lamp.slot).unwrap().row[1]),
        f64::from(at(lamp) as f32)
    );
    assert_eq!(scene.placed.rows[0].model[13], at(mark) as f32);
}

/// Play at random, some frames not drawn at all: doors, a glass one, a
/// glowing one, one with a mirror and one with a screen on it, a lamp and a
/// stain on a lift and loose drums, set going, stopped and put elsewhere.
/// What each pass has kept is what a scene that sees it all for the first
/// time makes of the same frame.
#[test]
fn what_is_kept_of_what_moves_is_what_is_made_afresh() {
    let root = fio_sim::assets::default_project_root();
    let door = |id: &str, x: f64, more: &str| brush(id, x, more).replace("4000", "60");
    let faces = r#""top":"tools/mirror.jpg","north":"tools/mirror.jpg","south":"tools/mirror.jpg","east":"tools/mirror.jpg","west":"tools/mirror.jpg","down":"tools/mirror.jpg""#;
    let screen = r#","textures":{"north":"tools/gui.png"},"gui_faces":{"north":{"size":[64,64],"enabled":true,"elements":[{"type":"text","name":"t","rect":[0,0,64,32],"text":"READY"}]}}"#;
    let on = r#","parent_mover":"lift""#;
    let ids = ["lift", "pane", "water", "glow", "mirror", "screen", "plain"];
    let mut brushes = vec![r#"{"id":"floor","pos":[0,-8,0],"size":[8192,16,8192]}"#.to_string()];
    for (i, more) in [
        "",
        r#","shader":"Glass""#,
        r#","is_water":true"#,
        r#","shader":"Glow","emissive":true"#,
        &format!(r#","textures":{{{faces}}}"#),
        screen,
        "",
    ]
    .iter()
    .enumerate()
    {
        brushes.push(door(ids[i], 400.0 + 200.0 * i as f64, more));
    }
    let mut things = vec![
        r#"{"type":"playerstart","pos":[0,48,0],"properties":{"id":"start","name":"start","primary":true}}"#.to_string(),
        format!(r#"{{"type":"light","pos":[400,80,0],"properties":{{"id":"lamp","name":"lamp","casts_shadows":true{on}}}}}"#),
        format!(r#"{{"type":"decal","pos":[400,48,0],"properties":{{"id":"mark","name":"mark","texture":"Banner01.png","pitch":-90{on}}}}}"#),
    ];
    for i in 0..4 {
        things.push(format!(r#"{{"type":"prop_physics","pos":[{},{},-300],"properties":{{"id":"drum{i}","name":"drum{i}","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","collision_size":[32,48,32],"physics_enabled":true,"no_collision":false}}}}"#, i * 100, 60 + i * 40));
    }
    let doc = format!(
        r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#,
        brushes.join(","),
        things.join(",")
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    let draw = |scene: &mut Scene, screens: &mut GuiScreens, w: &mut World, s: &mut PlaySession| {
        scene.sync(w, &[]);
        let runtime = s.drawn_runtime();
        let runtime = Some(&runtime as &dyn MoverRuntime);
        scene.sync_brush_poses(w, runtime);
        scene.aux_lights.sync(&root, w, runtime, &[], 0, 0.0);
        scene.sync_portals(w, Some(s));
        scene.sync_mirrors([0.0; 3], 8192.0);
        scene.sync_entities(w, Some(s), [0.0; 3]);
        scene.sync_effects(w, Some(s), [0.0; 3]);
        screens.pose(w, &scene.entities);
        screens.sync(w, Some(s), [0.0; 3], 0.0, 0.0);
    };
    let new = || {
        let mut scene = Scene::new();
        scene.set_display(fio_app::brush_shapes::Display::Overlay);
        scene
    };
    // Everything a pass takes, whatever order the pools have it in.
    let taken = |scene: &Scene, screens: &GuiScreens| -> Vec<(&'static str, String)> {
        let sorted = |mut v: Vec<String>| {
            v.sort();
            v.join("\n")
        };
        let of = |v: Vec<[Vertex; 3]>| sorted(v.iter().map(|t| format!("{t:?}")).collect());
        let shadows = scene.shadow_casters();
        let shadows = shadows.map(|(slot, c)| format!("{slot} {:?} {:?} {:?}", c.lo, c.hi, c.tris));
        let s = &scene.see_through;
        let rows = |t: &fio_sim::entity_table::EntityTable| {
            // (Whose each is: the rows may have gaps.)
            let row = |r| {
                Some(format!(
                    "{:?} {:?} {:?}",
                    t.handle(r)?,
                    t.pos(r),
                    t.model_base_matrix(r)
                ))
            };
            (0..t.count())
                .filter_map(row)
                .collect::<Vec<_>>()
                .join("\n")
        };
        vec![
            ("brushes", of(scene.triangles())),
            ("shadows", shadows.collect::<Vec<_>>().join("\n")),
            ("panes", format!("{:?} {:?} {:?}", s.glass, s.water, s.fog)),
            ("edges", format!("{:?}", scene.edges.rows)),
            (
                "lights",
                format!("{:?}", scene.lights.iter().collect::<Vec<_>>()),
            ),
            ("glows", format!("{:?}", scene.aux_lights.rows)),
            ("decals", format!("{:?}", scene.placed.rows)),
            ("mirrors", format!("{:?}", scene.mirrors.all)),
            ("things", rows(&scene.entities)),
            (
                "screens",
                of(screens
                    .verts
                    .chunks_exact(3)
                    .map(|t| {
                        std::array::from_fn(|i| {
                            let mut v = [0.0; 16];
                            v[..3].copy_from_slice(&t[i].pos);
                            v
                        })
                    })
                    .collect()),
            ),
        ]
    };
    let (mut scene, mut screens) = (new(), GuiScreens::new(&root));
    scene.textures = Some(fio_app::textures::Textures::new(&root));
    let mut seed = 5u64;
    let mut roll = move |n: usize| {
        seed = seed
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (seed >> 33) as usize % n
    };
    let (mut moving, mut still, mut saved) = (0, 0, None);
    for frame in 0..900 {
        match roll(24) {
            0..=2 => {
                let input = ["Open", "Close", "Toggle"][roll(3)];
                s.fire_input(&mut w, ids[roll(ids.len())], input, "");
            }
            3 => {
                let by = [0; 3].map(|_| roll(400) as f64 - 200.0);
                let row = roll(s.props.soma.len());
                s.props.soma.wake(row, Some(by));
            }
            // (The console's setpos.)
            4 => {
                let h = thing(&w, &format!("drum{}", roll(4)));
                let at = [0; 3].map(|_| 30.0 + roll(300) as f64);
                w.set_thing_pos(h, at.into());
            }
            // A saved game, put back later.
            6 if frame % 2 == 0 || saved.is_none() => {
                saved = Some(s.capture_save(&w, "m.json", "2026-01-01T00:00:00"));
            }
            6 => {
                let save = saved.clone().unwrap();
                let plan = fio_format::savegame::plan(save, None, "m.json", true).unwrap();
                s.restore_save(&mut w, plan);
            }
            // Some frames of nothing to do, and a stall.
            5 => _ = s.advance(&mut w, 0.5, Held::default()),
            _ => {}
        }
        // (Now and then just on a tick.)
        let dt = [1.0 / 144.0, 1.0 / 60.0, 1.0 / 75.0, 1.0 / 240.0][roll(4)];
        if frame % 300 > 250 {
            s.advance(&mut w, 0.1, Held::default());
        }
        s.advance(&mut w, dt, Held::default());
        s.place_things(&w);
        if roll(5) == 0 {
            continue;
        }
        draw(&mut scene, &mut screens, &mut w, &mut s);
        match s.motion.is_empty() {
            true => still += 1,
            false => moving += 1,
        }
        if frame % 13 != 0 {
            continue;
        }
        let (mut afresh, mut screens_afresh) = (new(), GuiScreens::new(&root));
        // (Its pictures are loaded.)
        std::mem::swap(&mut afresh.textures, &mut scene.textures);
        draw(&mut afresh, &mut screens_afresh, &mut w, &mut s);
        std::mem::swap(&mut afresh.textures, &mut scene.textures);
        let made = taken(&afresh, &screens_afresh);
        for ((what, kept), (_, made)) in taken(&scene, &screens).iter().zip(&made) {
            assert!(kept == made, "frame {frame}: {what}:\n{kept}\n\n{made}");
            assert!(*what == "panes" || !made.is_empty(), "no {what} at all");
        }
    }
    println!("{moving} frames of something moving, {still} of nothing");
    assert!(moving > 100);
    // And in the editor again, as authored.
    s.stop(&mut w);
    scene.sync(&mut w, &[]);
    scene.sync_brush_poses(&w, None);
    let set_of = |s: &Scene| {
        let mut v: Vec<_> = s.triangles().iter().map(|t| format!("{t:?}")).collect();
        v.sort();
        v
    };
    let kept = set_of(&scene);
    let mut afresh = new();
    afresh.textures = scene.textures.take();
    afresh.sync(&mut w, &[]);
    assert!(kept == set_of(&afresh), "as authored after Stop");
}

/// Things go and come while a lift with a lamp and a stain on it and loose
/// drums are drawn between ticks: one before them all in the map, so that a
/// gap lies before every row that moves; so many that the rows are numbered
/// anew in the middle of it, more than once; and moving ones themselves. No
/// step of what moves is broken, and what is kept is what a scene that sees
/// the frame for the first time makes.
#[test]
fn a_gap_and_rows_numbered_anew_break_no_step() {
    let root = fio_sim::assets::default_project_root();
    let on = r#","parent_mover":"lift""#;
    let mut things = vec![
        r#"{"type":"playerstart","pos":[0,48,0],"properties":{"id":"start","name":"start","primary":true}}"#.to_string(),
    ];
    for i in 0..4 {
        things.push(format!(r#"{{"type":"light","pos":[{},50,900],"properties":{{"id":"far{i}","name":"far{i}"}}}}"#, i * 100));
    }
    things.push(format!(
        r#"{{"type":"light","pos":[600,80,0],"properties":{{"id":"lamp","name":"lamp"{on}}}}}"#
    ));
    things.push(format!(r#"{{"type":"decal","pos":[600,48,0],"properties":{{"id":"mark","name":"mark","texture":"Banner01.png","pitch":-90{on}}}}}"#));
    for i in 0..3 {
        things.push(format!(r#"{{"type":"prop_physics","pos":[{},400,-300],"properties":{{"id":"drum{i}","name":"drum{i}","render_mode":"model","model_path":"assets/models/Oil_Drum.obj","collision_size":[32,48,32],"physics_enabled":true,"no_collision":false,"gravity":false,"linear_damping":0.0}}}}"#, i * 300));
    }
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"id":"floor","pos":[0,-8,0],"size":[8192,16,8192]}},{}],"things":[{}]}}"#,
        brush("lift", 600.0, ""),
        things.join(",")
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    s.fire_input(&mut w, "lift", "Open", "");
    let up = Some([0.0, 120.0, 0.0]);
    (0..3).for_each(|row| s.props.soma.wake(row, up));
    for _ in 0..30 {
        s.tick(&mut w, Held::default());
    }
    let new = || {
        let mut scene = Scene::new();
        let mut models = fio_app::models::Models::new(&root);
        models.blocking = true;
        scene.models = Some(models);
        scene
    };
    let draw = |scene: &mut Scene, w: &mut World, s: &PlaySession| {
        scene.sync(w, &[]);
        let runtime = s.drawn_runtime();
        scene.sync_brush_poses(w, Some(&runtime as &dyn MoverRuntime));
        scene.sync_entities(w, Some(s), [0.0; 3]);
        scene.sync_effects(w, Some(s), [0.0; 3]);
    };
    let taken = |scene: &Scene| -> Vec<(&'static str, String)> {
        let t = &scene.entities;
        let row = |r| {
            let of = (t.pos(r), t.model_base_matrix(r), t.visible(r), t.rank(r));
            Some(format!("{:?} {of:?}", t.handle(r)?))
        };
        let m = scene.models.as_ref().unwrap();
        let runs = m.runs.iter().map(|r| {
            let at = r.instances.start as usize..r.instances.end as usize;
            format!("{} {:?}", r.class, &m.instances[at])
        });
        vec![
            (
                "things",
                (0..t.count())
                    .filter_map(row)
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
            ("models", runs.collect::<Vec<_>>().join("\n")),
            ("sprites", format!("{:?}", scene.sprites.instances())),
            (
                "lights",
                format!("{:?}", scene.lights.iter().collect::<Vec<_>>()),
            ),
            ("decals", format!("{:?}", scene.placed.rows)),
        ]
    };
    let mut scene = new();
    scene.textures = Some(fio_app::textures::Textures::new(&root));
    let ids = ["lamp", "mark", "drum0", "drum1", "drum2"];
    let moving = ids.map(|id| thing(&w, id));
    let far = [0, 1, 2, 3].map(|i| thing(&w, &format!("far{i}")));
    let (mut last, mut seed) = (Vec::<(Handle, f64)>::new(), 9u32);
    let (mut anew, mut gaps, mut passed, mut checked) = (0, 0, 0, 0);
    let mut some: Vec<Handle> = Vec::new();
    // One that comes, and the frame its body was there to be set going.
    let mut drum: Option<Handle> = None;
    let (mut begun, mut drums) = (usize::MAX, 0);
    for frame in 0..260 {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let dt = (1.0 + (f64::from(seed >> 24) / 256.0 - 0.5) * 0.25) / 144.0;
        let came = w.things.len();
        // One of the map's first, before all that moves.
        if matches!(frame, 30 | 120) {
            s.remove_objects(&mut w, &[fio_world::ObjectRef::Thing(far[frame / 100])]);
        }
        // Many: sixty in one frame, and gone in the next.
        if frame > 40 {
            if some.is_empty() {
                for _ in 0..60 {
                    s.clone_thing(&mut w, far[3], 8.0).unwrap();
                    some.push(w.things.handle(w.things.len() - 1));
                }
            } else {
                s.remove_session_things(&mut w, &std::mem::take(&mut some));
            }
        }
        // A drum beside them, set going, and gone on its way.
        match frame % 40 {
            3 => {
                s.clone_thing(&mut w, moving[4], 300.0).unwrap();
                drum = Some(w.things.handle(w.things.len() - 1));
                begun = usize::MAX;
            }
            35 => s.remove_session_things(&mut w, &[drum.take().unwrap()]),
            _ => {}
        }
        let body = drum.and_then(|h| s.props.row_of(h));
        if let Some(row) = body.filter(|_| begun == usize::MAX) {
            s.props.soma.wake(row, up);
            begun = frame;
        }
        passed += usize::from(w.things.len() != came);
        s.advance(&mut w, dt, Held::default());
        s.place_things(&w);
        let numbered = scene.entities.rows_version();
        draw(&mut scene, &mut w, &s);
        let t = &scene.entities;
        let squeezed = frame > 0 && t.rows_version() != numbered;
        if squeezed {
            assert!(s.motion.len() >= 5, "frame {frame}: in the middle of it");
            anew += 1;
        }
        let first = t.row(moving[0]).unwrap();
        gaps += usize::from((0..first).any(|r| t.handle(r).is_none()));
        // Each a step of its speed times the frame's time from where it was.
        let now: Vec<(Handle, f64)> = moving
            .iter()
            .chain(&drum)
            .map(|&h| (h, t.pos(t.row(h).unwrap())[1]))
            .collect();
        for &(h, a) in last.iter().filter(|_| frame > 4) {
            let Some(&(_, b)) = now.iter().find(|n| n.0 == h) else {
                continue;
            };
            let off = ((b - a) - 120.0 * dt).abs() / 2.0;
            // (One set going has its first step before it.)
            let goes = Some(h) != drum || begun.saturating_add(12) < frame;
            assert!(
                !goes || off < 0.02,
                "{h:?}, frame {frame}: {a} to {b} in {dt} ({off} ticks off)"
            );
            drums += usize::from(goes && Some(h) == drum);
        }
        last = now;
        if squeezed || frame % 13 == 0 {
            checked += 1;
            let mut afresh = new();
            std::mem::swap(&mut afresh.textures, &mut scene.textures);
            draw(&mut afresh, &mut w, &s);
            std::mem::swap(&mut afresh.textures, &mut scene.textures);
            for ((what, kept), (_, made)) in taken(&scene).iter().zip(&taken(&afresh)) {
                assert!(kept == made, "frame {frame}: {what}:\n{kept}\n\n{made}");
            }
        }
    }
    assert!(drums > 20, "a drum that came was seen to go: {drums}");
    println!("things passed in {passed} frames, a gap before all that moves in {gaps}, numbered anew {anew} times, held to a fresh scene in {checked}");
    assert!(
        anew >= 2 && gaps > 40 && passed > 200,
        "{anew} {gaps} {passed}"
    );
}

/// `SetColor` on a Light: the new colour is the map's at once, and comes in
/// the picture over 0.3 seconds, also on a light that moves.
#[test]
fn a_light_fades_into_the_colour_it_is_set_to() {
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"id":"floor","pos":[0,-8,0],"size":[8192,16,8192]}},{}],"things":[
        {{"type":"playerstart","pos":[0,48,0],"properties":{{"id":"start","primary":true}}}},
        {{"type":"light","pos":[600,80,0],"properties":{{"type":"light","id":"rider","name":"rider","colour":[255,0,0],"parent_mover":"lift"}}}},
        {{"type":"light","pos":[0,80,200],"properties":{{"type":"light","id":"lamp","name":"lamp","colour":[255,0,0]}}}}]}}"#,
        brush("lift", 600.0, ""),
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    let mut scene = Scene::new();
    s.fire_input(&mut w, "lift", "Open", "");
    let ids = ["lamp", "rider"].map(|id| (id, thing(&w, id)));
    let mut colours = |s: &mut PlaySession, w: &mut World| {
        s.place_things(w);
        scene.sync(w, &[]);
        scene.sync_entities(w, Some(&*s), [0.0; 3]);
        ids.map(|(_, h)| {
            let row = scene.lights.get(h.slot).expect("lit").row;
            [row[4], row[5], row[6]]
        })
    };
    s.tick(&mut w, Held::default());
    assert_eq!(colours(&mut s, &mut w), [[1.0, 0.0, 0.0]; 2]);
    for (id, h) in ids {
        s.fire_input(&mut w, id, "SetColor", "0 0 255");
        let row = w.things.row(h).unwrap();
        let now = w.things.props[row].get("colour");
        assert_eq!(now, Some(&fio_json::parse("[0,0,255]").unwrap()));
    }
    let mut last = 0.0;
    for tick in 0..=18 {
        let [lamp, rider] = colours(&mut s, &mut w);
        assert_eq!(lamp, rider, "one that moves fades the same");
        let blue = tick as f32 / 18.0;
        assert!((lamp[2] - blue).abs() < 1e-5, "{lamp:?} after {tick} ticks");
        assert!(
            (lamp[0] - (1.0 - blue)).abs() < 1e-5,
            "{lamp:?} after {tick} ticks"
        );
        assert!(tick == 0 || lamp[2] > last);
        last = lamp[2];
        s.tick(&mut w, Held::default());
    }
    assert_eq!(s.colour_fades().count(), 0);
    assert_eq!(colours(&mut s, &mut w), [[0.0, 0.0, 1.0]; 2]);
}

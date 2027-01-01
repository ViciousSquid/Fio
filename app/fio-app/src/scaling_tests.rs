//! What the levels of quality change is seen in what is drawn, and a texture
//! that scrolls goes by on what is solid and on what is seen through. On
//! whatever adapter there is, with no window.

use crate::gfx::{Camera, Card, Gfx, ViewJob};
use crate::App;
use fio_app::drawn::Drawn;
use fio_app::graphics::{Graphics, Knob};
use fio_app::quality::{Lighting, Quality, LEVELS};

/// An app on `doc` whose project is `root`, looking along -z from `eye`.
fn app(tag: &str, doc: &str, root: &std::path::Path, eye: [f32; 3]) -> Option<App> {
    let mut gfx = match Card::open(wgpu::Instance::default(), None) {
        Ok(card) => Gfx::make(card),
        Err(e) => {
            eprintln!("no adapter, skipped: {e}");
            return None;
        }
    };
    gfx.wait_for_materials();
    let ed = fio_editor::Editor::load_doc(
        &fio_json::parse(doc).unwrap(),
        fio_editor::default_registry(Some(&fio_sim::assets::default_project_root())),
        crate::new_context(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap();
    let mut a = crate::headless_app(ed, crate::console_tests::temp_root(tag));
    a.root = root.to_path_buf();
    let mut models = fio_app::models::Models::new(root);
    models.blocking = true;
    a.scene.models = Some(models);
    a.scene.textures = Some(fio_app::textures::Textures::new(root));
    a.scene.terrain.wait = true;
    a.gfx = Some(gfx);
    a.cam.pos = eye;
    (a.cam.yaw, a.cam.pitch) = (-std::f32::consts::FRAC_PI_2, 0.0);
    Some(a)
}

fn draw(a: &mut App, cam: Camera) -> Vec<[u8; 4]> {
    a.sync_scene();
    a.scene.textures.as_mut().unwrap().wait();
    a.sync_scene();
    let g = a.gfx.as_mut().unwrap();
    g.finish_advanced(true);
    a.sync_scene();
    let g = a.gfx.as_mut().unwrap();
    let c = g.bench_3d(&[cam], 160, 100, true).1.expect("read back");
    c.rgba
        .chunks_exact(4)
        .map(|p| p.try_into().unwrap())
        .collect()
}

/// A texture's picture goes by as its sidecar says, in Play alone, on a
/// brush and on a model that is seen through; one without a word stands.
#[test]
fn a_scrolling_texture_goes_by() {
    let root = crate::console_tests::temp_root("scroll-root");
    let at = |p: &str| root.join("assets").join(p);
    for d in ["textures", "models"] {
        std::fs::create_dir_all(at(d)).unwrap();
    }
    // Red on the left, blue on the right.
    let half = image::RgbImage::from_fn(64, 64, |x, _| {
        image::Rgb(if x < 32 { [250, 10, 10] } else { [10, 10, 250] })
    });
    half.save(at("textures/moves.png")).unwrap();
    half.save(at("textures/stands.png")).unwrap();
    // Half a picture in eight frames.
    let speed = 0.5 / (8.0 * crate::TICK_DT);
    let sidecar = format!(r#"{{"scroll": [{speed}, 0]}}"#);
    std::fs::write(at("textures/moves.mat.json"), sidecar).unwrap();
    for name in ["moves", "stands"] {
        let mtl = format!("newmtl m\nKd 1 1 1\nd 0.6\nmap_Kd ../textures/{name}.png\n");
        std::fs::write(at(&format!("models/{name}.mtl")), mtl).unwrap();
        let obj = format!(
            "mtllib {name}.mtl\nv -40 -40 0\nv 40 -40 0\nv 40 40 0\nv -40 40 0\n\
             vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvn 0 0 1\nusemtl m\n\
             f 1/1/1 2/2/1 3/3/1\nf 1/1/1 3/3/1 4/4/1\n"
        );
        std::fs::write(at(&format!("models/{name}.obj")), obj).unwrap();
    }
    let model = |name: &str, x: i32| {
        format!(
            r#"{{"type":"prop","pos":[{x},0,-100],"properties":{{"type":"prop","name":"{name}","id":"{name}","render_mode":"model","model_path":"assets/models/{name}.obj"}}}}"#
        )
    };
    let doc = format!(
        r#"{{"version":5,"brushes":[
            {{"id":"b","name":"b","pos":[0,70,-110],"size":[64,48,8],"textures":{{"north":"moves.png","south":"moves.png"}}}},
            {{"id":"f","name":"f","pos":[0,-400,0],"size":[900,16,900]}}],
          "things":[{},{},
            {{"type":"playerstart","pos":[0,-350,0],"properties":{{"type":"playerstart","id":"s","name":"s"}}}},
            {{"type":"light","pos":[0,20,60],"properties":{{"type":"light","id":"l","name":"l","radius":900.0,"intensity":2.0}}}}]}}"#,
        model("moves", -45),
        model("stands", 45),
    );
    let eye = [0.0, 20.0, 60.0];
    for lighting in [Lighting::Simple, Lighting::Full] {
        let Some(mut a) = app(&format!("scroll-{lighting:?}"), &doc, &root, eye) else {
            return;
        };
        a.set_lighting(lighting);
        // (Its look alone: no light of a frame before, and no grain.)
        let cam = a.cam;
        a.toggle_play();
        assert!(a.playing(), "{}", a.ui.status);
        // How much redder than blue each of the three is, on its left and on
        // its right: `[moves, stands, brush]`.
        let sides = |p: &[[u8; 4]]| {
            let red = |x: usize, y: usize| {
                let p = p[y * 160 + x];
                i32::from(p[0]) - i32::from(p[2])
            };
            [
                [red(59, 56), red(71, 56)],
                [red(88, 56), red(101, 56)],
                [red(75, 35), red(85, 35)],
            ]
        };
        let first = draw(&mut a, cam);
        if let Some(to) = std::env::var_os("FIO_SCROLL_PICTURE") {
            let bytes: Vec<u8> = first.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
            let to = std::path::Path::new(&to).join(format!("{lighting:?}.png"));
            image::save_buffer(to, &bytes, 160, 100, image::ColorType::Rgb8).unwrap();
        }
        let first = sides(&first);
        let step = |a: &mut App, n: usize| {
            for _ in 0..n {
                a.play_frame(crate::TICK_DT);
                a.sim_home();
            }
        };
        step(&mut a, 8);
        let half = sides(&draw(&mut a, cam));
        step(&mut a, 8);
        let whole = sides(&draw(&mut a, cam));
        println!("{lighting:?}: {first:?}, {half:?}, {whole:?}");
        for (i, name) in ["see-through", "one that stands", "a brush"]
            .iter()
            .enumerate()
        {
            let [left, right] = first[i];
            let seen = (left - right).abs() > 40 && (left > 0) != (right > 0);
            assert!(seen, "{lighting:?}, {name}: {first:?}");
            let turned = (half[i][0] > 0) != (left > 0) && (half[i][1] > 0) != (right > 0);
            assert_eq!(turned, i != 1, "{lighting:?}, {name}: {first:?} {half:?}");
            let back = (whole[i][0] > 0) == (left > 0) && (whole[i][1] > 0) == (right > 0);
            assert!(back, "{lighting:?}, {name}: {first:?} {whole:?}");
        }
        a.toggle_play();
        // As it was made, in Edit.
        let edit = sides(&draw(&mut a, cam));
        let off = edit.as_flattened().iter().zip(first.as_flattened());
        let off = off.map(|(a, b)| (a - b).abs()).max().unwrap();
        assert!(off < 8, "{lighting:?}: {edit:?}, {first:?}");
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// What the view of `cam` draws with `g`'s rows.
fn drawn(a: &mut App, cam: Camera, g: Graphics) -> Drawn {
    a.scene.graphics = g;
    let g = a.scene.graphics;
    a.ui.settings.graphics = g;
    a.apply_graphics();
    a.sync_scene();
    a.scene.textures.as_mut().unwrap().wait();
    a.sync_scene();
    let chunks = a.scene.pools.brush_chunks.clone();
    let gfx = a.gfx.as_mut().unwrap();
    let f = gfx.figures_now(&[ViewJob::D3(cam)], &chunks);
    f.expect("figures").drawn
}

/// Models far off: fewer triangles where less detail is asked for, all of
/// them where more is, and none of what is too small to be seen, or too far
/// off, but for what a player can take.
#[test]
fn models_scale_with_the_distance() {
    let root = crate::console_tests::temp_root("scale-root");
    std::fs::create_dir_all(root.join("assets/models")).unwrap();
    // A ball of twenty thousand triangles, 20 units to its radius.
    const N: usize = 100;
    let mut obj = String::new();
    for i in 0..=N {
        let up = std::f32::consts::PI * i as f32 / N as f32;
        for k in 0..N {
            let round = std::f32::consts::TAU * k as f32 / N as f32;
            let (x, z) = (up.sin() * round.cos(), up.sin() * round.sin());
            obj += &format!("v {} {} {}\n", 20.0 * x, 20.0 * up.cos(), 20.0 * z);
        }
    }
    for i in 0..N {
        for k in 0..N {
            let at = |i: usize, k: usize| 1 + i * N + k % N;
            let (a, b, c, d) = (at(i, k), at(i, k + 1), at(i + 1, k + 1), at(i + 1, k));
            obj += &format!("f {a} {b} {c}\nf {a} {c} {d}\n");
        }
    }
    std::fs::write(root.join("assets/models/dense.obj"), obj).unwrap();
    let ball = |i: i32, z: i32| {
        let x = (i % 6 - 3) * 60;
        let take = i == 5;
        format!(
            r#"{{"type":"prop","pos":[{x},0,{z}],"properties":{{"type":"prop","name":"m{i}","id":"m{i}","render_mode":"model","collect_enabled":{take},"model_path":"assets/models/dense.obj"}}}}"#
        )
    };
    let things: Vec<_> = (0..12).map(|i| ball(i, -60 - i * 20)).collect();
    let doc = format!(
        r#"{{"version":5,"brushes":[],"things":[{}]}}"#,
        things.join(",")
    );
    let Some(mut a) = app("scale-models", &doc, &root, [0.0, 0.0, 0.0]) else {
        return;
    };
    let cam = a.cam;
    a.gfx.as_mut().unwrap().fog.far = 400.0;
    let mut of = |detail: f32, small: f32, distance: f32| {
        let mut g = Graphics::at(Quality::Low);
        g.set(Knob::ModelDetail, detail);
        g.set(Knob::SmallObjects, small);
        g.set(Knob::ModelDistance, distance);
        drawn(&mut a, cam, g).tris
    };
    let all = [50.0, 100.0, 200.0].map(|d| of(d, 0.0, 100.0));
    println!("triangles at half, whole and double detail: {all:?}");
    assert!(all[0] < all[1] && all[1] < all[2], "{all:?}");
    let few = of(100.0, 60.0, 100.0);
    let near = of(100.0, 0.0, 10.0);
    println!("... without what is under 60 pixels: {few}, or far off: {near}");
    for less in [few, near] {
        assert!(500 < less && less < all[1] / 2, "{less} of {all:?}");
    }
    assert_eq!(of(100.0, 0.0, 100.0), all[1], "and all of it again");
    std::fs::remove_dir_all(&root).unwrap();
}

/// Every level draws a map with everything in it, one with water, mirrors,
/// a portal and a terrain, and the card refuses nothing.
#[test]
fn every_level_draws() {
    let root = fio_sim::assets::default_project_root();
    let doc = std::fs::read_to_string(root.join("maps/_SHOWCASE.json")).unwrap();
    let Some(mut a) = app("scale-levels", &doc, &root, [0.0; 3]) else {
        return;
    };
    a.sync_scene();
    let cam = crate::frame_camera(&a.scene).0;
    let mut before: Option<Vec<[u8; 4]>> = None;
    for level in LEVELS {
        a.choose_quality(Some(level));
        assert_eq!(a.scene.graphics, Graphics::at(level));
        let picture = draw(&mut a, cam);
        let g = a.gfx.as_ref().unwrap();
        assert_eq!(g.trouble.said(), None, "{level:?}");
        assert_eq!(g.lighting(), a.scene.graphics.lighting(), "{level:?}");
        assert!(picture.iter().any(|p| *p != picture[0]), "{level:?}: blank");
        if let Some(b) = &before {
            assert!(*b != picture, "{level:?} is another picture");
        }
        before = Some(picture);
    }
}

/// A sign painted on a wall is there at every level of quality, and with the
/// row of scorch marks at its least (owner, 2027-01-01).
#[test]
fn a_maps_signs_are_seen_at_every_level() {
    let root = crate::console_tests::temp_root("signs-root");
    let dir = root.join("assets/textures/decals");
    std::fs::create_dir_all(&dir).unwrap();
    let red = image::RgbaImage::from_pixel(64, 64, image::Rgba([250, 10, 10, 255]));
    red.save(dir.join("sign.png")).unwrap();
    let doc = r#"{"version":5,"brushes":[{"id":"w","name":"w","pos":[0,0,-110],"size":[400,400,16]}],
        "things":[{"type":"decal","pos":[0,0,-102],"properties":{"type":"decal","id":"sign","name":"sign",
            "texture":"decals/sign.png","width":64.0,"height":64.0,"depth":16.0,"yaw":90.0}},
          {"type":"light","pos":[0,20,60],"properties":{"type":"light","id":"l","name":"l","radius":900.0,"intensity":2.0}}]}"#;
    let Some(mut a) = app("signs", doc, &root, [0.0; 3]) else {
        return;
    };
    let cam = a.cam;
    for level in LEVELS {
        a.choose_quality(Some(level));
        a.scene.graphics.set(Knob::Decals, 0.0);
        let p = draw(&mut a, cam);
        // The middle is red, the wall beside it is not.
        let red = |x: usize| i32::from(p[50 * 160 + x][0]) - i32::from(p[50 * 160 + x][1]);
        println!("{level:?}: {} on the sign, {} beside it", red(80), red(10));
        assert!(red(80) > 60 && red(10).abs() < 30, "{level:?}");
    }
    std::fs::remove_dir_all(&root).unwrap();
}

/// Blood lies on the wall at every level of quality; what an explosion
/// leaves does not at Low (owner, 2027-01-01: "low should not leave out
/// blood").
#[test]
fn blood_is_seen_at_every_level() {
    use fio_sim::combat::{BloodDecal, BloodKind};
    use fio_sim::explosions::Scorch;
    let root = fio_sim::assets::default_project_root();
    let doc = r#"{"version":5,"brushes":[{"id":"w","name":"w","pos":[0,0,-110],"size":[400,400,16]},
            {"id":"f","name":"f","pos":[0,-400,0],"size":[900,16,900]}],
        "things":[{"type":"playerstart","pos":[0,-350,0],"properties":{"type":"playerstart","id":"s","name":"s"}},
          {"type":"light","pos":[0,20,60],"properties":{"type":"light","id":"l","name":"l","radius":900.0,"intensity":2.0}}]}"#;
    let Some(mut a) = app("blood", doc, &root, [0.0; 3]) else {
        return;
    };
    let cam = a.cam;
    a.toggle_play();
    assert!(a.playing(), "{}", a.ui.status);
    for level in LEVELS {
        a.choose_quality(Some(level));
        // The left and the right half: how unlike the bare wall they are.
        let mut with = |marks: bool| {
            let s = a.session.as_mut().unwrap();
            let born = s.clock;
            s.gunfire.blood.clear();
            s.gunfire.blood_version += 1;
            s.explosions.scorches.clear();
            if marks {
                s.gunfire.blood.push(BloodDecal {
                    centre: [-50.0, 0.0, -102.0],
                    forward: [0.0, 0.0, -1.0],
                    width: 80.0,
                    depth: 48.0,
                    height: 80.0,
                    roll: 0.0,
                    variant: 4,
                    kind: BloodKind::Wall,
                    mirrored: false,
                    born,
                    on: None,
                });
                s.explosions.scorches.push(Scorch {
                    centre: [50.0, 0.0, -102.0],
                    forward: [0.0, 0.0, -1.0],
                    width: 80.0,
                    depth: 48.0,
                    image: "scorch.png",
                    born,
                    roll: 0.0,
                });
            }
            draw(&mut a, cam)
        };
        let (bare, marked) = (with(false), with(true));
        let changed = |right: bool| {
            let half = (0..bare.len()).filter(|i| (i % 160 >= 80) == right);
            half.filter(|&i| (0..3).any(|c| bare[i][c].abs_diff(marked[i][c]) > 25))
                .count()
        };
        let (blood, scorch) = (changed(false), changed(true));
        println!("{level:?}: blood changes {blood} pixels, the scorch mark {scorch}");
        assert!(blood > 150, "{level:?}: {blood}");
        assert_eq!(scorch > 150, level != Quality::Low, "{level:?}: {scorch}");
    }
}

/// A flyer's spit is seen at every level of quality, in the air and where it
/// hit (owner, 2027-01-01).
#[test]
fn spit_is_seen_at_every_level() {
    use fio_sim::combat::{BloodDecal, BloodKind};
    let root = fio_sim::assets::default_project_root();
    let doc = r#"{"version":5,"brushes":[{"id":"w","name":"w","pos":[0,0,-110],"size":[400,400,16]},
            {"id":"f","name":"f","pos":[0,-400,0],"size":[900,16,900]}],
        "things":[{"type":"playerstart","pos":[0,-350,0],"properties":{"type":"playerstart","id":"s","name":"s"}},
          {"type":"light","pos":[0,20,60],"properties":{"type":"light","id":"l","name":"l","radius":900.0,"intensity":2.0}}]}"#;
    let Some(mut a) = app("spit", doc, &root, [0.0; 3]) else {
        return;
    };
    let cam = a.cam;
    a.toggle_play();
    assert!(a.playing(), "{}", a.ui.status);
    for level in LEVELS {
        a.choose_quality(Some(level));
        let mut with = |flies: bool, lies: bool| {
            let s = a.session.as_mut().unwrap();
            let born = s.clock;
            s.monsters.combat.projectiles.clear();
            s.gunfire.spit.clear();
            s.gunfire.blood_version += 1;
            if flies {
                let (at, still) = ([0.0, 0.0, -80.0], [0.0; 3]);
                // (A monster's: the player's own are not shown near by.)
                s.monsters.combat.projectiles.add(at, still, 99, 0.0, 5.0);
            }
            if lies {
                s.gunfire.spit.push(BloodDecal {
                    centre: [0.0, 0.0, -102.0],
                    forward: [0.0, 0.0, -1.0],
                    width: 100.0,
                    depth: 48.0,
                    height: 100.0,
                    roll: 0.0,
                    variant: 1,
                    kind: BloodKind::Wall,
                    mirrored: false,
                    born,
                    on: None,
                });
            }
            draw(&mut a, cam)
        };
        let bare = with(false, false);
        let changed = |p: &[[u8; 4]]| {
            let differs = |i: &usize| (0..3).any(|c| bare[*i][c].abs_diff(p[*i][c]) > 40);
            (0..bare.len()).filter(differs).count()
        };
        let (ball, splat) = (changed(&with(true, false)), changed(&with(false, true)));
        println!("{level:?}: the ball changes {ball} pixels, the splat {splat}");
        assert!(ball > 60 && splat > 250, "{level:?}: {ball} {splat}");
    }
}

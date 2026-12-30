
// ---- pictures (temporary, only on the drawing machine) ----
use fio_app::quality::Lighting as PicLight;
fn pic_env(k: &str) -> String { std::env::var(k).unwrap_or_default() }
fn pic_out() -> PathBuf { let p = PathBuf::from(pic_env("FILM_OUT")); std::fs::create_dir_all(&p).unwrap(); p }
fn pic_dress(a: &mut App) {
    let root = fio_sim::assets::default_project_root();
    let gfx = crate::gfx::Gfx::make(crate::gfx::Card::open_as(wgpu::Instance::default(), None, None).unwrap_or_else(|e| panic!("{e}")));
    let mut models = fio_app::models::Models::new(&root);
    models.blocking = true;
    a.scene.models = Some(models);
    a.scene.textures = Some(fio_app::textures::Textures::new(&root));
    a.scene.terrain.wait = true;
    a.scene.sky.panoramas.set_root(&root);
    a.scene.sky.panoramas.wait = true;
    a.gfx = Some(gfx);
    a.set_lighting(PicLight::Full);
    let g = a.gfx.as_mut().unwrap();
    g.later.make_all(2, |_| true);
    g.finish_advanced(true);
    println!("FILM lit {}", g.lighting() == PicLight::Full);
}
/// A match in one of the package's arenas.
fn pic_match(tag: &str, map: &str, mode: &str, bots: usize, mixed: &str) -> App {
    use std::io::Write as _;
    let dir = folder(tag);
    let project = dir.join("multiplayer");
    crate::example_game_tests::copy(&example("multiplayer"), &project);
    let mut f = std::fs::OpenOptions::new().append(true).open(project.join("game/data/match.txt")).unwrap();
    write!(f, "\n\nmenu no\nmode {mode}\nskill normal\nbots {bots}\nmixed {mixed}\ntime_limit 0\nfrag_limit 0\ncapture_limit 0\ncountdown 0\n").unwrap();
    let ed = fio_editor::Editor::open(project.join(format!("maps/{map}.json")), fio_editor::default_registry(None), crate::new_context()).unwrap();
    let mut a = crate::headless_app(ed, project);
    a.nav_map_changed();
    pic_dress(&mut a);
    a.toggle_play();
    a.session.as_mut().unwrap().reseed(5);
    a.grabbed = true;
    pic_go(&mut a, 30);
    a
}
/// A map by itself, in Play.
fn pic_map(tag: &str, map: &Path, gore: usize) -> App {
    let root = fio_sim::assets::default_project_root();
    let ed = fio_editor::Editor::open(map.to_path_buf(), fio_editor::default_registry(Some(&root)), crate::new_context()).unwrap();
    let mut a = crate::headless_app(ed, crate::console_tests::temp_root(tag));
    a.root.clone_from(&root);
    pic_dress(&mut a);
    a.toggle_play();
    let s = a.session.as_mut().unwrap();
    s.reseed(5);
    s.gunfire.set_gore_level(gore);
    a.grabbed = true;
    pic_go(&mut a, 2);
    a
}
fn pic_go(a: &mut App, n: usize) { for _ in 0..n { a.play_frame(crate::TICK_DT); a.sim_home(); a.sync_scene(); } }
fn pic_stand(a: &mut App, at: [f32; 5]) {
    let s = a.session.as_mut().unwrap();
    let b = &mut s.players[0].body;
    b.pos = fio_math::Vec3::new(at[0], at[1], at[2]);
    b.velocity = Default::default();
    b.angle = std::f64::consts::FRAC_PI_2 - f64::from(at[3]).to_radians();
    b.pitch = f64::from(at[4]).to_radians();
}
fn pic_cam(a: &App, at: [f32; 5], fov: f32) -> crate::gfx::Camera {
    let mut c = a.play_cam.unwrap();
    c.pos = [at[0], at[1], at[2]];
    c.yaw = at[3].to_radians();
    c.pitch = at[4].to_radians();
    c.view = None;
    c.fov_y = fov;
    c
}
fn pic_towards(eye: [f64; 3], to: [f64; 3]) -> [f32; 5] {
    let d: [f64; 3] = std::array::from_fn(|k| to[k] - eye[k]);
    [eye[0] as f32, eye[1] as f32, eye[2] as f32, d[2].atan2(d[0]).to_degrees() as f32, d[1].atan2(d[0].hypot(d[2])).to_degrees() as f32]
}
fn pic_take(a: &mut App, c: crate::gfx::Camera, w: u32, h: u32, times: usize) -> image::RgbImage {
    a.sync_scene();
    a.scene.textures.as_mut().unwrap().wait();
    a.sync_scene();
    let p = a.gfx.as_mut().unwrap().bench_3d(&vec![c; times], w, h, true).1.expect("read back");
    image::load_from_memory(&p.ppm()).unwrap().into_rgb8()
}
fn pic_save(p: &image::RgbImage, file: &Path, q: u8) {
    let f = std::io::BufWriter::new(std::fs::File::create(file).unwrap());
    image::codecs::jpeg::JpegEncoder::new_with_quality(f, q).encode_image(p).unwrap();
}
fn pic_beside(all: &[image::RgbImage], row: usize) -> image::RgbImage {
    let (w, h) = all[0].dimensions();
    let rows = all.len().div_ceil(row) as u32;
    let mut out = image::RgbImage::new(w * row as u32, h * rows);
    for (i, p) in all.iter().enumerate() { image::imageops::replace(&mut out, p, i64::from(w) * (i % row) as i64, i64::from(h) * (i / row) as i64); }
    out
}
/// Of all the pixels, those that are darker by more than 14, in a thousand, and by how much on average.
fn pic_differs(off: &image::RgbImage, on: &image::RgbImage) -> (f64, f64) {
    let (mut n, mut sum) = (0u64, 0u64);
    for (p, q) in off.pixels().zip(on.pixels()) {
        let d = (0..3).map(|k| p.0[k].saturating_sub(q.0[k])).max().unwrap();
        if d > 14 { n += 1; sum += u64::from(d); }
    }
    (n as f64 * 1000.0 / f64::from(off.width() * off.height()), sum as f64 / n.max(1) as f64)
}
fn pic_lamps(which: &str) -> Vec<(String, [f64; 3])> {
    // name=x,y,z;name=...
    which.split(';').filter(|s| !s.is_empty()).map(|s| {
        let (n, p) = s.split_once('=').unwrap();
        let v: Vec<f64> = p.split(',').map(|v| v.trim().parse().unwrap()).collect();
        (n.to_string(), [v[0], v[1], v[2]])
    }).collect()
}

/// `playershadows` off and on, the same frame.
#[test]
#[ignore = "FILM"]
fn pics_shadows() {
    let out = pic_out();
    let map = pic_env("FILM_MAP");
    let mut a = pic_match(&format!("pics-shadows-{map}"), &map, "free", 1, "no");
    let bot = rows(&mut a).into_iter().find(|r| r.bot).unwrap().name;
    a.cmd_player_shadows("1");
    println!("FILM {map} {bot}: on {}", a.scene.graphics.on(fio_app::graphics::Knob::PlayerShadows));
    for (name, foot) in pic_lamps(&pic_env("FILM_LAMPS")) {
        let mut best = [0.0f64; 6];
        let mut seen = 0;
        for beside in 0..5 {
            let round = f64::from(beside) * std::f64::consts::TAU / 5.0;
            command(&mut a, &format!("setpos {bot} {} {} {}", foot[0] + 110.0 * round.cos(), foot[1], foot[2] + 110.0 * round.sin()));
            for _ in 0..4 {
                pic_go(&mut a, 11);
                let r = row(&mut a, &bot);
                if r.out { continue; }
                for way in 0..6 {
                    let t = f64::from(way) * std::f64::consts::TAU / 6.0 + 0.3;
                    let eye = [r.at[0] + 250.0 * t.cos(), r.at[1] + 70.0, r.at[2] + 250.0 * t.sin()];
                    let c = pic_cam(&a, pic_towards(eye, [r.at[0], r.at[1] - 30.0, r.at[2]]), 62.0);
                    a.cmd_player_shadows("0");
                    let off = pic_take(&mut a, c, 480, 270, 2);
                    a.cmd_player_shadows("1");
                    let on = pic_take(&mut a, c, 480, 270, 2);
                    let (n, by) = pic_differs(&off, &on);
                    seen += 1;
                    if n * by > best[way as usize] {
                        best[way as usize] = n * by;
                        a.cmd_player_shadows("0");
                        let off = pic_take(&mut a, c, 1280, 720, 6);
                        a.cmd_player_shadows("1");
                        let on = pic_take(&mut a, c, 1280, 720, 6);
                        pic_save(&pic_beside(&[off, on], 2), &out.join(format!("{map}_{}_{way}.jpg", name.replace(' ', "_"))), 88);
                        println!("FILM {map} {name} {way}: {n:.1} in 1000 darker by {by:.0}; bot {:?} eye {eye:.0?}", r.at);
                    }
                }
            }
        }
        println!("FILM {map} {name} seen {seen} best {best:.0?}");
    }
}

/// What they cost, by turns.
#[test]
#[ignore = "FILM"]
fn pics_shadows_cost() {
    let map = pic_env("FILM_MAP");
    for bots in [1usize, 8] {
        let mut a = pic_match(&format!("pics-cost-{map}-{bots}"), &map, "free", bots, "no");
        let names: Vec<String> = rows(&mut a).into_iter().filter(|r| r.bot).map(|r| r.name).collect();
        for (name, foot) in pic_lamps(&pic_env("FILM_LAMPS")) {
            for (i, n) in names.iter().enumerate() {
                let t = i as f64 * std::f64::consts::TAU / names.len() as f64;
                command(&mut a, &format!("setpos {n} {} {} {}", foot[0] + 90.0 * t.cos(), foot[1], foot[2] + 90.0 * t.sin()));
            }
            pic_go(&mut a, 8);
            let eye = pic_lamps(&pic_env("FILM_EYES")).into_iter().find(|e| e.0 == name).unwrap().1;
            println!("FILM {name}: {} fighters there", rows(&mut a).iter().filter(|r| r.bot && !r.out && (r.at[0] - foot[0]).hypot(r.at[2] - foot[2]) < 250.0).count());
            for light in [PicLight::Full, PicLight::Simple] {
                a.set_lighting(light);
                a.gfx.as_ref().unwrap().later.make_all(2, |_| true);
                let c = pic_cam(&a, pic_towards(eye, [foot[0], foot[1] - 40.0, foot[2]]), 80.0);
                let (mut off, mut on) = (Vec::new(), Vec::new());
                let mut pics = Vec::new();
                for round in 0..14 {
                    for (switch, to) in [("0", &mut off), ("1", &mut on)] {
                        a.cmd_player_shadows(switch);
                        a.sync_scene();
                        let t = a.gfx.as_mut().unwrap().bench_3d(&[c; 12], 1920, 1080, false).0;
                        if round > 1 { to.extend(t[3..].iter().copied()); }
                        if round == 13 { pics.push(pic_take(&mut a, c, 960, 540, 4)); }
                    }
                }
                let mid = |v: &mut Vec<f64>| { v.sort_by(f64::total_cmp); v[v.len() / 2] };
                let (o, n) = (mid(&mut off), mid(&mut on));
                println!("FILM cost {map} {name} {} bots {light:?}: off {o:.3} ms, on {n:.3} ms, {:+.3}; seen {:?}", names.len(), n - o, pic_differs(&pics[0], &pics[1]));
                pic_save(&pic_beside(&pics, 2), &pic_out().join(format!("cost_{map}_{}_{bots}_{light:?}.jpg", name.replace(' ', "_"))), 85);
            }
        }
    }
}

/// A map by itself, a film from where a player stands: FILM_FILE, FILM_AT, FILM_TICKS, FILM_SHOTS (ticks to shoot at), FILM_WARM.
#[test]
#[ignore = "FILM"]
fn pics_film() {
    let out = pic_out();
    let num = |k: &str, or: usize| pic_env(k).parse().unwrap_or(or);
    let mut a = pic_map(&format!("pics-film-{}", pic_env("FILM_TAG")), Path::new(&pic_env("FILM_FILE")), num("FILM_GORE", 1));
    let shoot: Vec<usize> = pic_env("FILM_SHOTS").split(',').filter_map(|v| v.parse().ok()).collect();
    let views: Vec<[f32; 5]> = pic_env("FILM_AT").split(';').map(|p| { let v: Vec<f32> = p.split(',').map(|v| v.parse().unwrap()).collect(); v.try_into().unwrap() }).collect();
    let clean = !pic_env("FILM_FREE").is_empty();
    for (n, at) in views.into_iter().enumerate() {
        pic_stand(&mut a, at);
        pic_go(&mut a, num("FILM_WARM", 40));
        for tick in 0..num("FILM_TICKS", 2) {
            if shoot.contains(&tick) { let s = a.session.as_mut().unwrap(); println!("FILM click {} blood {}", s.click(), s.gunfire.blood.len()); }
            pic_go(&mut a, 1);
            if tick % 2 == 0 {
                let c = if clean { pic_cam(&a, at, 62.0) } else { let mut c = a.play_cam.unwrap(); c.fov_y = 62.0; c };
                let p = pic_take(&mut a, c, 1280, 720, 1);
                pic_save(&p, &out.join(format!("v{n}_{:04}.jpg", tick / 2)), 88);
            }
        }
        let s = a.session.as_ref().unwrap();
        println!("FILM view {n} blood {} eye {:?}", s.gunfire.blood.len(), a.play_cam.unwrap().pos);
    }
}

/// Small pictures round each place, on a sheet: where a picture for the menu may be from.
#[test]
#[ignore = "FILM"]
fn pics_survey() {
    let out = pic_out();
    let map = pic_env("FILM_MAP");
    let mut a = pic_match(&format!("pics-survey-{map}"), &map, &pic_env("FILM_MODE"), pic_env("FILM_BOTS").parse().unwrap_or(0), "yes");
    for (name, at) in pic_lamps(&pic_env("FILM_LAMPS")) {
        let mut all = Vec::new();
        for up in [-4.0f32, 14.0] {
            for way in 0..6 {
                let c = pic_cam(&a, [at[0] as f32, at[1] as f32, at[2] as f32, way as f32 * 60.0, up], 75.0);
                pic_take(&mut a, c, 480, 270, 3);
                pic_go(&mut a, 2);
                all.push(pic_take(&mut a, c, 480, 270, 6));
            }
        }
        pic_save(&pic_beside(&all, 6), &out.join(format!("{map}_{name}.jpg")), 82);
    }
}

/// Whole pictures: FILM_CAMS is lines of `name x,y,z,yaw,pitch,fov[,ticks before]`.
#[test]
#[ignore = "FILM"]
fn pics_cams() {
    let out = pic_out();
    let map = pic_env("FILM_MAP");
    let mut a = pic_match(&format!("pics-cams-{map}"), &map, &pic_env("FILM_MODE"), pic_env("FILM_BOTS").parse().unwrap_or(0), "yes");
    for line in std::fs::read_to_string(pic_env("FILM_CAMS")).unwrap().lines().filter(|l| !l.trim().is_empty()) {
        let (name, at) = line.split_once(' ').unwrap();
        let v: Vec<f32> = at.split(',').map(|v| v.trim().parse().unwrap()).collect();
        pic_go(&mut a, v.get(6).map_or(4, |t| *t as usize));
        let c = pic_cam(&a, [v[0], v[1], v[2], v[3], v[4]], v[5]);
        pic_take(&mut a, c, 1600, 900, 12);
        pic_go(&mut a, 1);
        let p = pic_take(&mut a, c, 1600, 900, 8);
        pic_save(&p, &out.join(format!("{name}.jpg")), 92);
    }
}

// ---- film of a practice match (temporary, only on the drawing machine) ----
fn film_open(dir: &Path, map: &str, mode: &str, seed: u64) -> App {
    use std::io::Write as _;
    let project = dir.join("multiplayer");
    crate::example_game_tests::copy(&example("multiplayer"), &project);
    if let Ok(more) = std::env::var("FIO_TRAIN_ARENAS") { crate::example_game_tests::copy(Path::new(&more), &project); }
    let mut f = std::fs::OpenOptions::new().append(true).open(project.join("game/data/match.txt")).unwrap();
    write!(f, "\n\nmenu no\nmode {mode}\nskill normal\nbots 8\nmixed yes\ntime_limit 0\nfrag_limit 0\ncapture_limit 0\n").unwrap();
    let ed = fio_editor::Editor::open(project.join(format!("maps/{map}.json")), fio_editor::default_registry(None), crate::new_context()).unwrap();
    let mut a = crate::headless_app(ed, project);
    a.nav_map_changed();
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
    a.ui.settings.graphics = fio_app::graphics::Graphics::read("");
    a.scene.graphics = a.ui.settings.graphics.clone();
    a.toggle_play();
    let s = a.session.as_mut().unwrap();
    assert!(s.game.is_some());
    s.reseed(seed);
    s.gunfire.set_gore_level(3);
    a.grabbed = true;
    run(&mut a, 1);
    crate::example_game_tests::key(&mut a, KeyCode::KeyV, true);
    a
}
#[derive(Clone)]
struct Fall { tick: usize, who: String, by: String, rocket: bool, gib: bool, at: [f64; 3], from: [f64; 3], near: usize }
fn film_step(a: &mut App) { a.play_frame(crate::TICK_DT); a.sim_home(); }
#[test]
#[ignore = "FILM"]
fn film_practice() {
    let say = |n: &str, or: &str| std::env::var(n).unwrap_or(or.into());
    let num = |n: &str, or: &str| say(n, or).parse::<usize>().unwrap();
    let (map, mode, seed) = (say("FILM_MAP", "CTF_Tunnel"), say("FILM_MODE", "free"), num("FILM_SEED", "7") as u64);
    let (w, h) = (num("FILM_W", "1280") as u32, num("FILM_H", "720") as u32);
    let out = PathBuf::from(say("FILM_OUT", "/tmp/film"));
    std::fs::create_dir_all(&out).unwrap();
    let (length, pre, post) = (num("FILM_LOOK", "14400"), num("FILM_PRE", "130"), num("FILM_POST", "130"));
    let dir = folder("film-practice");
    // First without pictures: who falls when, and where everybody is then.
    let mut a = film_open(&dir.join("a"), &map, &mode, seed);
    let (mut tracks, mut falls): (Vec<Vec<(String, [f64; 3], bool)>>, Vec<Fall>) = (Vec::new(), Vec::new());
    let (mut last, mut rockets): (Vec<Row>, Vec<(usize, [f64; 3])>) = (Vec::new(), Vec::new());
    let mut flying: Vec<[f64; 3]> = Vec::new();
    let mut gibs: Vec<(usize, f64, [f64; 3])> = Vec::new();
    for tick in 0..length {
        film_step(&mut a);
        let now: Vec<[f64; 3]> = { let p = &a.session.as_ref().unwrap().monsters.combat.projectiles;
            (0..p.len()).filter(|&i| p.weapon[i] == "gun3").map(|i| p.pos[i].map(f64::from)).collect() };
        for was in &flying { if !now.iter().any(|n| (0..3).all(|k| (n[k] - was[k]).abs() < 60.0)) { rockets.push((tick, *was)); } }
        flying = now;
        for g in &a.session.as_ref().unwrap().explosions.gibs { if !gibs.iter().any(|o| o.1 == g.1 && o.2 == g.0) { gibs.push((tick, g.1, g.0)); } }
        let all = rows(&mut a);
        for r in all.iter().filter(|r| r.bot) {
            let Some(o) = last.iter().find(|o| o.name == r.name) else { continue };
            if r.deaths > o.deaths {
                let by = all.iter().filter(|k| k.bot && last.iter().any(|l| l.name == k.name && k.frags > l.frags)).map(|k| (k.name.clone(), k.at)).next();
                let near = |p: [f64; 3], far: f64| (0..3).map(|k| (p[k] - o.at[k]).powi(2)).sum::<f64>().sqrt() < far;
                falls.push(Fall { tick, who: r.name.clone(), by: by.as_ref().map_or(String::new(), |b| b.0.clone()), from: by.map_or(o.at, |b| b.1),
                    gib: false,
                    rocket: rockets.iter().any(|x| tick - x.0 <= 3 && near(x.1, 330.0)), at: o.at,
                    near: all.iter().filter(|k| k.bot && !k.out && near(k.at, 700.0)).count() });
            }
        }
        tracks.push(all.iter().filter(|r| r.bot).map(|r| (r.name.clone(), r.at, r.out)).collect());
        last = all;
    }
    for f in &mut falls {
        let near = |p: [f64; 3]| (0..3).map(|k| (p[k] - f.at[k]).powi(2)).sum::<f64>().sqrt() < 120.0;
        if let Some(g) = gibs.iter().find(|g| g.0.abs_diff(f.tick) <= 8 && near(g.2)) { f.gib = true; f.tick = g.0; f.at = g.2; }
    }
    println!("FILM {} gibs", gibs.len());
    println!("FILM {} falls, {} by rockets, in {} s", falls.len(), falls.iter().filter(|f| f.rocket).count(), length / 60);
    for f in &falls { println!("FILM fall {} {} by {} rocket {} gib {} near {} at {:?}", f.tick, f.who, f.by, f.rocket, f.gib, f.near, f.at.map(|v| v as i32)); }
    // The best of them: rockets first, then wherever most are; apart in time.
    let mut order: Vec<&Fall> = falls.iter().filter(|f| f.tick > 400 && f.tick + post < length && f.gib && !f.by.is_empty() && f.by != f.who).collect();
    order.sort_by_key(|f| std::cmp::Reverse((f.near + if f.rocket { 3 } else { 0 }, f.tick)));
    let (mut chosen, most): (Vec<Fall>, usize) = (Vec::new(), num("FILM_CLIPS", "3"));
    for f in order { if chosen.len() < most && chosen.iter().all(|c| c.tick.abs_diff(f.tick) > pre + post + 10) { chosen.push(f.clone()); } }
    chosen.sort_by_key(|f| f.tick);
    // A camera for each: near enough, seeing the fall and what leads to it.
    let sees = |a: &App, x: [f64; 3], y: [f64; 3]| { let v = |p: [f64; 3]| fio_math::Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32); a.session.as_ref().unwrap().grid.has_line_of_sight(v(x), v(y), true) };
    let mut eyes = Vec::new();
    for (n, f) in chosen.iter().enumerate() {
        let mut best = (f64::MIN, [0.0; 3]);
        let (far, up): (&[f64], &[f64]) = [(&[165.0, 200.0][..], &[10.0, 50.0][..]), (&[230.0, 300.0], &[-10.0, 30.0])][n % 2];
        for turn in 0..32 { for &r in far { for &u in up {
            let t = turn as f64 * std::f64::consts::TAU / 32.0;
            let eye = [f.at[0] + r * t.cos(), f.at[1] + u, f.at[2] + r * t.sin()];
            if !sees(&a, f.at, eye) { continue; }
            // (Not right against a wall.)
            let room = [[60.0, 0.0, 0.0], [-60.0, 0.0, 0.0], [0.0, 0.0, 60.0], [0.0, 0.0, -60.0], [0.0, 40.0, 0.0], [0.0, -25.0, 0.0]].iter().filter(|d| sees(&a, eye, std::array::from_fn(|k| eye[k] + d[k]))).count() as f64;
            let mut points = room * 6.0;
            for tick in (f.tick - pre..f.tick + post).step_by(12) { for (name, at, gone) in &tracks[tick] {
                if *gone || !sees(&a, *at, eye) { continue; }
                let (d, c): ([f64; 3], [f64; 3]) = (std::array::from_fn(|k| at[k] - eye[k]), std::array::from_fn(|k| f.at[k] - eye[k]));
                let len = |v: [f64; 3]| v.iter().map(|x| x * x).sum::<f64>().sqrt();
                let ahead = (0..3).map(|k| d[k] * c[k]).sum::<f64>() / (len(d) * len(c)).max(1.0);
                if ahead > 0.75 && len(d) > 110.0 && len(d) < 1600.0 { points += if *name == f.who { 3.0 } else if *name == f.by { 3.0 } else { 1.0 }; }
            } }
            if points > best.0 { best = (points, eye); }
        } } }
        println!("FILM clip {n} at {} {} by {} rocket {} eye {:?} worth {:.0}", f.tick, f.who, f.by, f.rocket, best.1.map(|v| v as i32), best.0);
        eyes.push(best.1);
    }
    a.toggle_play();
    drop(a);
    // The same match again, on film.
    let mut a = film_open(&dir.join("b"), &map, &mode, seed);
    a.sync_scene();
    let mut list = String::new();
    let mut shown = 0;
    let (mut mine, mut water) = (fio_app::lens_water::LensWater::default(), fio_app::lens_water::LensWater::default());
    let end = chosen.last().map_or(0, |f| f.tick + post);
    for tick in 0..end {
        film_step(&mut a);
        let Some(n) = chosen.iter().position(|f| (f.tick - pre - 60..f.tick + post).contains(&tick)) else { if tick % 4 == 0 { a.sync_scene(); } continue };
        a.sync_scene();
        let f = &chosen[n];
        if tick < f.tick - pre { continue; }
        a.scene.textures.as_mut().unwrap().wait();
        a.sync_scene();
        let t = (tick as f64 - f.tick as f64) / 60.0;
        let slide = t * 14.0;
        let to = [f.at[0], f.at[1] + 6.0, f.at[2]];
        let d0: [f64; 3] = std::array::from_fn(|k| to[k] - eyes[n][k]);
        let flat = (d0[0] * d0[0] + d0[2] * d0[2]).sqrt().max(1.0);
        let eye = [eyes[n][0] - d0[2] / flat * slide, eyes[n][1], eyes[n][2] + d0[0] / flat * slide];
        let d: [f64; 3] = std::array::from_fn(|k| to[k] - eye[k]);
        let mut c = a.play_cam.unwrap();
        c.pos = eye.map(|v| v as f32);
        c.yaw = d[2].atan2(d[0]) as f32;
        c.pitch = d[1].atan2((d[0] * d[0] + d[2] * d[2]).sqrt()) as f32;
        c.view = None;
        c.fov_y = 66.0;
        // The lens of the camera that films, not the player's.
        let (e, to) = (c.pos.map(f64::from), c.forward().map(f64::from));
        for l in [&mut mine, &mut water] {
            l.frame(crate::TICK_DT, false, false, [f64::from(c.yaw), f64::from(c.pitch)]);
            l.bloodied(&a.session.as_ref().unwrap().explosions.gibs, e, to);
        }
        let g = a.gfx.as_mut().unwrap();
        g.lens_drops[0].clear();
        if n == 0 { g.lens_drops[0].extend(mine.rows()); }
        let still = n == 0 && [f.tick + 6, f.tick + 45, f.tick + 120].contains(&tick);
        let picture = g.bench_3d(&[c], w, h, true).1.expect("read back");
        let rgb = image::load_from_memory(&picture.ppm()).unwrap().into_rgb8();
        let file = std::io::BufWriter::new(std::fs::File::create(out.join(format!("f{shown:05}.jpg"))).unwrap());
        image::codecs::jpeg::JpegEncoder::new_with_quality(file, 88).encode_image(&rgb).unwrap();
        list += &format!("{shown}\t{n}\t{tick}\t{}\t{}\t{}\n", f.who, f.by, f.rocket);
        shown += 1;
        if still {
            // And the same drops as water.
            g.lens_drops[0].clear();
            g.lens_drops[0].extend(water.rows().map(|mut r| { r[5] = 0.0; r }));
            let p = g.bench_3d(&[c], 1920, 1080, true).1.unwrap(); image::load_from_memory(&p.ppm()).unwrap().save(out.join(format!("water_{tick}.png"))).unwrap();
            g.lens_drops[0].clear();
            g.lens_drops[0].extend(mine.rows());
            let p = g.bench_3d(&[c], 1920, 1080, true).1.unwrap(); image::load_from_memory(&p.ppm()).unwrap().save(out.join(format!("still_{n}_{tick}.png"))).unwrap(); }
        if tick == f.tick { println!("FILM {} is out: {}", f.who, rows(&mut a).iter().any(|r| r.name == f.who && r.out)); }
    }
    std::fs::write(out.join("list.tsv"), list).unwrap();
    println!("FILM {shown} pictures");
    let _ = std::fs::remove_dir_all(&dir);
}

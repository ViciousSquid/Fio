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
#[test]
#[ignore = "FILM"]
fn film_lens() {
    let out = PathBuf::from(std::env::var("FILM_OUT").unwrap());
    std::fs::create_dir_all(&out).unwrap();
    let at: Vec<f32> = std::env::var("FILM_AT").unwrap().split(',').map(|v| v.parse().unwrap()).collect();
    let dir = folder("film-lens");
    let mut a = film_open(&dir.join("a"), &std::env::var("FILM_MAP").unwrap(), "free", 5);
    for _ in 0..30 { a.play_frame(crate::TICK_DT); a.sim_home(); a.sync_scene(); }
    let mut l = fio_app::lens_water::LensWater::default();
    for tick in 0..330 {
        a.play_frame(crate::TICK_DT); a.sim_home(); a.sync_scene();
        if tick < 3 { a.scene.textures.as_mut().unwrap().wait(); a.sync_scene(); }
        let mut c = a.play_cam.unwrap();
        c.pos = [at[0], at[1], at[2]];
        // It looks about, slowly, then faster.
        let t = tick as f32 / 60.0;
        c.yaw = at[3].to_radians() + 0.10 * (t * 0.8).sin() + 0.16 * (t * 0.35).sin();
        c.pitch = at[4].to_radians() + 0.02 * (t * 1.1).sin();
        c.view = None;
        c.fov_y = 66.0;
        l.frame(crate::TICK_DT, false, false, [f64::from(c.yaw), f64::from(c.pitch)]);
        if tick == 20 { l.bloodied(&[([100.0, 0.0, 0.0], 1.0)], [0.0; 3], [1.0, 0.0, 0.0]); }
        let g = a.gfx.as_mut().unwrap();
        for (name, red) in [("water", 0.0f32), ("light", 0.55), ("wine", 1.0), ("dark", 1.7)] {
            if name != "wine" && tick % 2 == 1 && tick != 45 { continue; }
            g.lens_drops[0].clear();
            g.lens_drops[0].extend(l.rows().map(|mut r| { r[5] *= red; r }));
            let (w, h) = if name == "wine" { (1920, 1080) } else { (960, 540) };
            let p = g.bench_3d(&[c], w, h, true).1.unwrap();
            let rgb = image::load_from_memory(&p.ppm()).unwrap().into_rgb8();
            let file = std::io::BufWriter::new(std::fs::File::create(out.join(format!("{name}_{tick:04}.jpg"))).unwrap());
            image::codecs::jpeg::JpegEncoder::new_with_quality(file, 92).encode_image(&rgb).unwrap();
        }
    }
    println!("FILM lens done");
    let _ = std::fs::remove_dir_all(&dir);
}

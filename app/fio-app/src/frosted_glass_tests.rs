//! Frosted glass (`glass_roughness`): what is behind the pane is smeared, and
//! what is beside it is not.

use crate::no_window::Shot;
use fio_app::renderers::Renderer;

/// Upright bars of light and dark, and a pane before the left half of them.
fn picture(renderer: Renderer, roughness: f64) -> image::RgbImage {
    let mut brushes = vec![
        r#"{"id":"panel","pos":[-120,60,-30],"size":[40,40,4],"textures":{"north":"tools/gui.png","south":"tools/gui.png"},"gui_faces":{"north":{"size":[64,64],"background_colour":[255,0,0]},"south":{"size":[64,64],"background_colour":[255,0,0]}}}"#.to_string(),
        r#"{"id":"lit","pos":[0,0,-60],"size":[640,400,8],"tint":[0.05,0.05,0.05]}"#.to_string(),
        format!(
            r#"{{"id":"pane","pos":[-150,0,40],"size":[300,400,8],"shader":"Glass","glass_color":[1,1,1],"glass_opacity":0.1,"glass_distortion":0,"glass_refraction":1.0,"glass_fresnel":0,"glass_roughness":{roughness}}}"#
        ),
    ];
    for i in -16..16 {
        let x = i * 20 + 5;
        brushes.push(format!(
            r#"{{"id":"bar{i}","pos":[{x},0,-50],"size":[10,400,8]}}"#
        ));
    }
    let doc = format!(
        r#"{{"version":5,"brushes":[{}],"things":[{{"type":"light","pos":[0,0,120],"properties":{{"type":"light","id":"lamp","name":"lamp","radius":900.0,"intensity":2.0}}}}]}}"#,
        brushes.join(",")
    );
    let root = fio_sim::assets::default_project_root();
    let ed = fio_editor::Editor::load_doc(
        &fio_json::parse(&doc).unwrap(),
        fio_editor::default_registry(Some(&root)),
        crate::new_context(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap();
    let dir = crate::console_tests::temp_root(&format!("frosted-{renderer:?}-{roughness}"));
    let mut a = crate::headless_app(ed, dir.clone());
    a.root.clone_from(&root);
    a.scene.textures = Some(fio_app::textures::Textures::new(&root));
    a.opts.max_frames = Some(2);
    a.opts.renderer = Some(renderer);
    let file = dir.join("glass.png");
    let shot = Shot::read(&format!("0,0,200,-90,0={}", file.display())).unwrap();
    a.run_unseen(&[shot], [240, 160]).unwrap();
    image::open(&file).expect("a picture").into_rgb8()
}

/// How much a pixel differs from the next, over the middle rows of `columns`.
fn sharp(i: &image::RgbImage, columns: std::ops::Range<u32>) -> f64 {
    let n = f64::from(columns.end - columns.start) * 40.0;
    let mut sum = 0.0;
    for y in 60..100 {
        for x in columns.clone() {
            sum += f64::from(i.get_pixel(x, y)[1].abs_diff(i.get_pixel(x + 1, y)[1]));
        }
    }
    sum / n
}

#[test]
fn frosted_glass_smears_the_picture_behind_it_and_nothing_else() {
    if crate::gfx::Card::open(wgpu::Instance::default(), None).is_err() {
        eprintln!("no adapter, skipped");
        return;
    }
    for renderer in [Renderer::Classic, Renderer::Advanced] {
        let of = |r: f64| {
            let i = picture(renderer, r);
            // (The lit panel is drawn after the glass.)
            let red = i.pixels().filter(|p| p[0] > 200 && p[1] < 60).count();
            assert_eq!(red > 0, r == 0.0, "{renderer:?} {r}: {red} red pixels");
            (sharp(&i, 30..90), sharp(&i, 150..210))
        };
        let [clear, half, full] = [0.0, 0.5, 1.0].map(of);
        println!("{renderer:?}: {clear:?} {half:?} {full:?}");
        assert!(clear.0 > 5.0, "clear glass shows the bars");
        assert!(half.0 < clear.0 * 0.35, "half frosted");
        assert!(full.0 < clear.0 * 0.15, "frosted: no bar is left");
        assert!((full.1 - clear.1).abs() < clear.1 * 0.1, "beside the pane");
    }
}

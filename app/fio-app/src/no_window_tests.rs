//! `--no-window`: pictures with no display. On whatever adapter there is.

use crate::no_window::Shot;
use fio_app::renderers::Renderer;

const FROM: [&str; 2] = ["0,150,400,-90,-10", "200,120,-200,120,5"];

/// `shots` of dLight_Test in Edit (nothing in it moves with the clock).
fn run(tag: &str, renderer: Renderer, shots: &[Shot]) {
    let root = fio_sim::assets::default_project_root();
    let ed = fio_editor::Editor::open(
        root.join("maps/dLight_Test.json"),
        fio_editor::default_registry(Some(&root)),
        crate::new_context(),
    )
    .unwrap();
    let mut a = crate::headless_app(ed, crate::console_tests::temp_root(tag));
    a.root.clone_from(&root);
    let mut models = fio_app::models::Models::new(&root);
    models.blocking = true;
    a.scene.models = Some(models);
    a.scene.textures = Some(fio_app::textures::Textures::new(&root));
    a.scene.terrain.wait = true;
    a.scene.sky.panoramas.set_root(&root);
    a.opts.max_frames = Some(3);
    a.opts.renderer = Some(renderer);
    a.run_unseen(shots, [240, 160]).unwrap();
    assert!(a.window.is_none());
}

#[test]
fn many_pictures_of_one_run_are_those_of_runs_of_their_own() {
    if crate::gfx::Card::open(wgpu::Instance::default(), None).is_err() {
        eprintln!("no adapter, skipped");
        return;
    }
    let dir = crate::console_tests::temp_root("no-window-pictures");
    for (n, renderer) in [Renderer::Classic, Renderer::Advanced]
        .into_iter()
        .enumerate()
    {
        let shot = |at: &str, name: &str| {
            let file = dir.join(format!("{n}-{name}"));
            Shot::read(&format!("{at}={}", file.display())).unwrap()
        };
        let both = [shot(FROM[0], "a.png"), shot(FROM[1], "b.png")];
        run("no-window-both", renderer, &both);
        let alone = shot(FROM[1], "alone.png");
        run("no-window-alone", renderer, std::slice::from_ref(&alone));
        let [a, b, alone] = [&both[0], &both[1], &alone]
            .map(|s| image::open(&s.file).expect("a picture").into_rgb8());
        assert_eq!(a.dimensions(), (240, 160));
        assert_ne!(a, b, "two places");
        // (Advanced's film grain moves with the frames: up and down, so the
        // picture's mean is the same; an exposure still easing would move it.)
        let mean =
            |i: &image::RgbImage| i.iter().map(|&x| f64::from(x)).sum::<f64>() / i.len() as f64;
        let off = b
            .iter()
            .zip(alone.iter())
            .map(|(x, y)| x.abs_diff(*y))
            .max();
        let most = if renderer == Renderer::Classic { 1 } else { 24 };
        println!(
            "{renderer:?}: {off:?}, means {} and {}",
            mean(&b),
            mean(&alone)
        );
        assert!(
            off <= Some(most),
            "{renderer:?}: {off:?} from a run of its own"
        );
        assert!((mean(&b) - mean(&alone)).abs() < 0.25, "{renderer:?}");
    }
}

#[test]
fn a_shot_is_a_place_a_look_and_a_file() {
    let s = Shot::read("1,2,-3.5,90,-10=out/a=b.png").unwrap();
    assert_eq!(s.at, Some([1.0, 2.0, -3.5, 90.0, -10.0]));
    assert_eq!(s.file, std::path::Path::new("out/a=b.png"));
    for wrong in [
        "1,2,3,4=a.png",
        "1,2,3,4,5",
        "1,2,3,4,5=",
        "1,2,3,4,x=a.png",
    ] {
        assert!(Shot::read(wrong).is_err(), "{wrong}");
    }
}

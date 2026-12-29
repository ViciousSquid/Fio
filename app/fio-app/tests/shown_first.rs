//! A map is opened with what it shows first: what the streaming has parked is
//! made without its 3D part, its pictures and models wait, and once it is
//! switched on or the rest is asked for the scene is what it would have been.

use fio_app::models::{Model, Models};
use fio_app::scene::Scene;
use fio_app::textures::Textures;
use fio_world::store::Parked;
use fio_world::World;
use std::path::{Path, PathBuf};
use std::time::Duration;

const EYE: [f64; 3] = [0.0; 3];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scene() -> Scene {
    let mut s = Scene::new();
    s.set_editing(true);
    s
}

/// What the 3D view is given, and the 2D views: in no order.
fn triangles(s: &Scene) -> Vec<Vec<u32>> {
    let bits =
        |t: &[fio_app::mapview::Vertex; 3]| t.iter().flatten().map(|v| v.to_bits()).collect();
    let mut out: Vec<Vec<u32>> = s.triangles().iter().map(bits).collect();
    out.sort_unstable();
    out
}

fn flat(s: &Scene) -> Vec<Vec<u32>> {
    let mut out = Vec::new();
    for v in 0..3 {
        let (fills, segs) = s.view_2d(v);
        let fills = fills
            .iter()
            .map(|t| t.iter().flatten().map(|x| x.to_bits()).collect());
        out.extend(fills.chain(segs.iter().map(|q| q.iter().map(|x| x.to_bits()).collect())));
    }
    out.sort_unstable();
    out
}

/// Every shipped map, every other brush parked as it opens.
#[test]
fn a_parked_brush_has_its_bounds_and_2d_views_and_its_3d_part_when_it_comes() {
    let mut parked = 0;
    for path in fio_format::pack_maps::files(&root().join("maps")) {
        let name = path.display();
        let mut w = fio_app::mapview::load_world(&path.to_string_lossy()).unwrap();
        let mut whole = scene();
        whole.sync(&mut w, &[]);
        let n = w.brushes.len();
        w.park_brushes((0..n).filter(|r| r % 2 == 1), true);
        let mut s = scene();
        s.sync(&mut w, &[]);
        assert_eq!(s.bounds, whole.bounds, "{name}");
        assert!(flat(&s) == flat(&whole), "{name}");
        assert!(s.brushes_drawn() <= whole.brushes_drawn());
        parked += whole.brushes_drawn() - s.brushes_drawn();
        // It comes near.
        w.unpark_all();
        s.sync(&mut w, &[]);
        assert_eq!(s.brushes_drawn(), whole.brushes_drawn(), "{name}");
        let (now, all) = (triangles(&s), triangles(&whole));
        let other = now.iter().zip(&all).find(|(a, b)| a != b).map(|(a, b)| {
            let f = |t: &[u32]| t.iter().map(|v| f32::from_bits(*v)).collect::<Vec<_>>();
            (f(a), f(b))
        });
        assert!(
            now == all,
            "{name}: {} of {}: {other:?}",
            now.len(),
            all.len()
        );
        // Parked again, and again there, it is not made anew.
        for on in [true, false] {
            w.park_brushes((0..n).filter(|r| r % 2 == 1), on);
            s.sync(&mut w, &[]);
            assert_eq!(s.rebuilt_last, 0, "{name}");
        }
    }
    assert!(parked > 1000, "{parked}");
}

fn world() -> World {
    let doc = fio_json::parse(
        r#"{"version":5,"brushes":[
            {"id":"near","pos":[0,0,0],"size":[64,64,64],"textures":{"top":"wood.png","north":"both.png"}},
            {"id":"far","pos":[9000,0,0],"size":[64,64,64],"textures":{"top":"brick.png","north":"both.png"}}],
          "things":[
            {"type":"prop_physics","pos":[100,0,0],"properties":{"name":"A","id":"a","render_mode":"model","model_path":"assets/models/Oil_Drum.obj"}},
            {"type":"prop_physics","pos":[9000,0,0],"properties":{"name":"B","id":"b","render_mode":"model","model_path":"assets/models/ball.obj"}},
            {"type":"prop_physics","pos":[9000,9,0],"properties":{"name":"C","id":"c","render_mode":"model","model_path":"assets/models/no_such_model.obj"}}]}"#,
    )
    .unwrap();
    let mut w = World::from_level(&doc).unwrap();
    w.park_brushes([1], true);
    w.park_things([1, 2], Parked::Thing);
    w
}

/// A project of its own with the textures the map names.
fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fio-shown-first-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("assets/textures")).unwrap();
    std::fs::create_dir_all(dir.join("assets/models")).unwrap();
    for (i, t) in ["wood", "both", "brick"].iter().enumerate() {
        let img = image::RgbaImage::from_pixel(100, 64, image::Rgba([i as u8 * 90, 9, 9, 255]));
        img.save(dir.join(format!("assets/textures/{t}.png")))
            .unwrap();
    }
    for m in ["Oil_Drum.obj", "ball.obj"] {
        std::fs::copy(
            root().join("assets/models").join(m),
            dir.join("assets/models").join(m),
        )
        .unwrap();
    }
    dir
}

fn with_assets(dir: &Path) -> Scene {
    let mut s = scene();
    s.textures = Some(Textures::new(dir));
    s.models = Some(Models::new(dir));
    s
}

/// The texture ids whose pixels have come, by name.
fn come(s: &Scene, name: &str) -> bool {
    let t = s.textures.as_ref().unwrap();
    let id = t.lookup(name).expect("it has an id at once").0;
    t.ready.iter().any(|r| r.1 == id)
}

fn model(s: &Scene, i: usize) -> &Model {
    &s.models.as_ref().unwrap().cache.models[i]
}

#[test]
fn what_is_shown_is_loaded_before_the_rest() {
    let dir = project("order");
    let mut w = world();
    let mut s = with_assets(&dir);
    s.ask(&w, EYE);
    s.sync(&mut w, &[]);
    let mut said = 0;
    let long = Duration::from_secs(60);
    s.wait_for_loads(&w, EYE, long, |_, part| {
        assert!((0.0..=1.0).contains(&part));
        said += 1;
    });
    assert!(said > 0 && s.waiting().is_none());
    assert!(come(&s, "wood.png") && come(&s, "both.png") && !come(&s, "brick.png"));
    assert!(matches!(model(&s, 0), Model::Ready { .. }));
    assert!(matches!(model(&s, 1), Model::Loading) && matches!(model(&s, 2), Model::Loading));
    // What nobody misses yet is not said to be missing.
    let missed = |s: &Scene| {
        s.models
            .as_ref()
            .unwrap()
            .cache
            .missed
            .lock()
            .unwrap()
            .clone()
    };
    assert!(missed(&s).is_empty());

    s.load_rest(&w, false);
    s.wait_for_loads(&w, EYE, long, |_, _| {});
    assert!(come(&s, "brick.png"));
    assert!(matches!(model(&s, 1), Model::Ready { .. }) && matches!(model(&s, 2), Model::Failed));
    assert_eq!(missed(&s), ["assets/models/no_such_model.obj"]);

    // Ids and layers are those of a scene that asked for all of it at once.
    let mut all = with_assets(&dir);
    all.sync(&mut w, &[]);
    let (a, b) = (s.textures.as_ref().unwrap(), all.textures.as_ref().unwrap());
    for name in ["wood.png", "both.png", "brick.png"] {
        assert_eq!(a.lookup(name), b.lookup(name), "{name}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A model that comes while a frame is being drawn asks for its picture then,
/// not at the next frame, which draws it as if it had come there.
#[test]
fn a_model_that_comes_between_frames_asks_for_its_pictures() {
    let dir = project("between");
    let ball = dir.join("assets/models/ball.obj");
    std::fs::write(
        &ball,
        "mtllib ball.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nusemtl a\nf 1/1 2/1 3/1\n",
    )
    .unwrap();
    let mtl = "newmtl a\nKd 1 1 1\nmap_Kd skin.png\n";
    std::fs::write(dir.join("assets/models/ball.mtl"), mtl).unwrap();
    std::fs::copy(
        dir.join("assets/textures/wood.png"),
        dir.join("assets/models/skin.png"),
    )
    .unwrap();
    let mut w = world();
    let mut s = with_assets(&dir);
    let long = Duration::from_secs(60);
    s.ask(&w, EYE);
    s.sync(&mut w, &[]);
    s.wait_for_loads(&w, EYE, long, |_, _| {});
    s.load_rest(&w, false);
    let since = std::time::Instant::now();
    while s.models_coming() && since.elapsed() < long {
        s.take_models();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(matches!(model(&s, 1), Model::Ready { .. }));
    let skin = |s: &Scene| {
        let t = s.textures.as_ref().unwrap();
        t.lookup_path("assets/models/skin.png")
    };
    let id = skin(&s).expect("asked for");
    // The frame after takes it up, and asks for nothing again.
    let version = s.models.as_ref().unwrap().version;
    s.wait_for_loads(&w, EYE, long, |_, _| {});
    let m = s.models.as_ref().unwrap();
    assert!(m.version > version && m.materials.iter().any(|g| g.tex == id));
    assert!(skin(&s) == Some(id));
    let t = s.textures.as_ref().unwrap();
    assert!(t.ready.iter().any(|r| r.1 == id));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A parked thing that comes near before the rest was asked for, and a
/// scripted run's wait, find everything.
#[test]
fn what_waits_comes_when_it_is_wanted() {
    let dir = project("wanted");
    let mut w = world();
    let mut s = with_assets(&dir);
    s.ask(&w, EYE);
    s.sync(&mut w, &[]);
    let t = s.textures.as_mut().unwrap();
    t.preload(["brick.png"]);
    t.wait();
    assert!(come(&s, "brick.png"));
    let m = s.models.as_mut().unwrap();
    m.cache.wait();
    assert!(matches!(model(&s, 1), Model::Ready { .. }) && matches!(model(&s, 2), Model::Failed));
    let _ = std::fs::remove_dir_all(&dir);
}

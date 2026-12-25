//! The shadow of a brush drawn with a picture that has holes is the picture's
//! (`shadow_maps::Caster::picture`), of a lamp in both renderers and of
//! Advanced's sun. On whatever adapter there is, with no window.

use super::tests::{open, picture_from};
use super::*;

/// A lamp over a panel over a floor, and the sun as high as it goes. The
/// panel's sides are nodraw, its top and bottom drawn with `PICTURE`.
const MAP: &str = r#"{
  "brushes": [
    {"id": "b-floor", "name": "floor", "pos": [0, -8, 0], "size": [600, 16, 600], "colour": [0.8, 0.8, 0.8]},
    {"id": "b-panel", "name": "panel", "pos": [0, 100, 0], "size": [160, 4, 160], "textures":
      {"top": "PICTURE", "down": "PICTURE", "north": "nodraw.png", "south": "nodraw.png", "east": "nodraw.png", "west": "nodraw.png"}}
  ],
  "things": [
    {"type": "playerstart", "pos": [250, 40, 250], "properties": {"id": "t-start", "ambient": 0.1,
      "hd_sky": "procedural", "hd_sun": true, "hd_clouds": false, "hd_sun_elevation": 89.5}},
    {"type": "light", "pos": [0, 300, 0], "properties":
      {"id": "t-lamp", "name": "lamp", "casts_shadows": true, "radius": 900, "intensity": 2.0}}
  ]
}"#;

/// Bars and gaps of eight texels, or no gap.
fn write_pictures(root: &std::path::Path) {
    let dir = root.join("assets/textures");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, gaps) in [("bars", true), ("plate", false)] {
        let texel = |x: u32, _| {
            let there = !gaps || x / 8 % 2 == 0;
            image::Rgba([200, 200, 200, if there { 255 } else { 0 }])
        };
        image::RgbaImage::from_fn(64, 64, texel)
            .save(dir.join(name).with_extension("png"))
            .unwrap();
    }
    // Nothing but a hole, black where nobody should see it.
    image::RgbaImage::new(64, 64)
        .save(dir.join("hole.png"))
        .unwrap();
}

fn app(tag: &str, picture: &str, gfx: Gfx) -> crate::App {
    let root = crate::console_tests::temp_root(tag);
    write_pictures(&root);
    let ed = fio_editor::Editor::load_doc(
        &fio_json::parse(&MAP.replace("PICTURE", picture)).unwrap(),
        fio_editor::default_registry(Some(&root)),
        fio_entities::EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap();
    let mut a = crate::headless_app(ed, root.clone());
    a.scene.textures = Some(fio_app::textures::Textures::new(&root));
    a.gfx = Some(gfx);
    a
}

fn app_in(advanced: bool, picture: &str) -> Option<crate::App> {
    let mut g = open(None)?;
    g.wait_for_materials();
    if advanced {
        g.set_renderer(Renderer::Advanced);
        g.finish_advanced(true);
    }
    let mut a = app(picture, &format!("{picture}.png"), g);
    if advanced {
        a.renderer = Renderer::Advanced;
    }
    Some(a)
}

/// How much of the floor under the panel is in the light, 0 to 1, seen from
/// under it.
fn lit(a: &mut crate::App) -> f64 {
    let rgba = picture_from(a, |scene| Camera {
        pos: [0.0, 90.0, 0.0],
        yaw: 0.0,
        pitch: -89.9,
        fov_y: 70.0,
        ..crate::frame_camera(scene).0
    });
    // (Of 240 x 160: what the panel is over, with the grid's lines on it.)
    let seen = (40..150).flat_map(|y| (90..150).map(move |x| (y * 240 + x) * 4));
    let n = seen.clone().count();
    seen.filter(|&at| rgba[at + 1] > 165).count() as f64 / n as f64
}

#[test]
fn a_grating_lets_the_light_through_its_holes() {
    for advanced in [false, true] {
        let floor_under = |picture: &str| {
            let mut a = app_in(advanced, picture)?;
            let seen = lit(&mut a);
            // (Only the brush that needs it is kept with its picture.)
            let g = a.gfx.as_ref().unwrap();
            let holes = !g.shadows.pool.pictures.data.is_empty();
            assert_eq!(holes, picture == "bars");
            Some(seen)
        };
        let (Some(bars), Some(plate)) = (floor_under("bars"), floor_under("plate")) else {
            return;
        };
        println!("advanced {advanced}: lit under bars {bars}, under a plate {plate}");
        assert!((0.2..0.7).contains(&bars), "in bars: {bars}");
        assert!(plate < 0.02, "all in its shadow: {plate}");
    }
}

/// What is a hole in the picture is not drawn: the floor behind it is seen.
/// (An Apple M5 drew it in Advanced, black, until a pixel left out was also
/// the end of its shading.)
#[test]
fn a_hole_is_seen_through() {
    for advanced in [false, true] {
        let Some(mut a) = app_in(advanced, "hole") else {
            return;
        };
        let rgba = picture_from(&mut a, |scene| Camera {
            pos: [0.0, 200.0, 0.0],
            yaw: 0.0,
            pitch: -89.9,
            fov_y: 40.0,
            ..crate::frame_camera(scene).0
        });
        // (The middle of 240 x 160, but for the grid's lines on the floor.)
        let mut seen: Vec<u8> = (50..110)
            .flat_map(|y| (90..150).map(move |x| (y * 240 + x) * 4 + 1))
            .map(|at| rgba[at])
            .collect();
        seen.sort_unstable();
        let most = seen[seen.len() / 10];
        println!("advanced {advanced}: {most}");
        assert!(most > 60, "advanced {advanced}: {most}");
    }
}

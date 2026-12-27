//! The lights of emissive brushes and of screens.

use fio_app::aux_lights::{
    auto_radius, colour_class, group, light_colour, shape, AuxLights, ColourClass, Screen, Shows,
};
use fio_app::gui_screens::{GuiScreens, GUI_DRAW_DISTANCE};

#[test]
fn colours_and_their_bins() {
    // As bright as it is, by its own strongest part.
    assert_eq!(light_colour([255.0; 3]), [1.0; 3]);
    let blue = light_colour([50.0, 100.0, 200.0]);
    assert!(
        blue[2] == 1.0 && blue[0] < blue[1] && blue[1] < blue[2],
        "{blue:?}"
    );
    let dim = light_colour([0.4, 6.8, 52.4]);
    assert!(dim[2] < 1.0 && dim[2] > 0.5, "{dim:?}");
    assert_eq!(colour_class([0.01; 3]), ColourClass::Dark);
    assert!(matches!(
        colour_class([69.0, 68.5, 62.5]),
        ColourClass::Grey(_)
    ));
    let (red, green) = (
        colour_class([200.0, 10.0, 10.0]),
        colour_class([10.0, 200.0, 10.0]),
    );
    assert!(
        matches!(red, ColourClass::Hue(..))
            && matches!(green, ColourClass::Hue(..))
            && red != green
    );
}

fn screen(x: f64, mean: [f64; 3]) -> Screen {
    let (width, height) = (40.0, 30.0);
    Screen {
        centre: [x, 60.0, 0.0],
        normal: [0.0, 0.0, 1.0],
        right: [1.0, 0.0, 0.0],
        up: [0.0, 1.0, 0.0],
        width,
        height,
        intensity: 1.0,
        radius: auto_radius(width * height),
        shows: Shows::Still(mean),
    }
}

#[test]
fn screens_side_by_side_share_a_light() {
    let (green, red) = ([70.0, 190.0, 65.0], [220.0, 40.0, 30.0]);
    let lights = |s: &[Screen]| -> Vec<_> { group(s).iter().map(|g| shape(s, g, 0.0)).collect() };
    let one = lights(&[screen(0.0, green)]);
    assert_eq!(one.len(), 1);
    // In front of it, in its colour.
    let row = one[0].0;
    assert!(
        row[2] > 0.0 && row[5] > row[4] && row[5] > row[6],
        "{row:?}"
    );
    // A row of them is one, between them, and a wider one.
    let two = lights(&[screen(0.0, green), screen(44.0, green)]);
    assert_eq!(two.len(), 1);
    assert!(
        (two[0].0[0] - 22.0).abs() < 1.0 && two[0].0[7] > row[7],
        "{two:?}"
    );
    // Not of another colour, and not across the room.
    assert_eq!(lights(&[screen(0.0, green), screen(44.0, red)]).len(), 2);
    assert_eq!(lights(&[screen(0.0, green), screen(900.0, green)]).len(), 2);
}

/// Brushes of a glow, a tint, a strength and a radius; put out, hidden and of
/// no strength; and one lit by its moving pictures.
const MAP: &str = r#"{"version": 5, "things": [], "brushes": [
    {"id": "b0", "pos": [0, 40, 0], "size": [64, 16, 24], "emissive": true, "shader": "Glow", "tint": [255, 40, 0]},
    {"id": "b1", "pos": [200, 40, 0], "size": [64, 16, 24], "emissive": true, "shader": "Glow", "colour": [0.2, 0.4, 0.9], "emissive_intensity": 2.5, "emissive_radius": 90},
    {"id": "b2", "pos": [400, 40, 0], "size": [64, 16, 24], "emissive": true, "shader": "Glow", "glow_off": true},
    {"id": "b3", "pos": [600, 40, 0], "size": [64, 16, 24], "emissive": true, "shader": "Glow", "emissive_intensity": 0},
    {"id": "b4", "pos": [800, 40, 0], "size": [64, 16, 24], "emissive": true, "is_water": true, "water_tint": [0.1, 0.9, 0.5]},
    {"id": "b5", "pos": [1000, 40, 0], "size": [64, 16, 24], "emissive": true, "shader": "Glow", "hidden": true},
    {"id": "b6", "pos": [1200, 40, 0], "size": [64, 16, 24], "shader": "Glow"},
    {"id": "b7", "pos": [1800, 40, 0], "size": [64, 16, 24], "emissive": true, "emissive_intensity": 3, "emissive_radius": 100,
     "textures": {"north": "effects/fire01.gif"}}]}"#;

#[test]
fn a_maps_glowing_brushes_light_it() {
    let root = fio_sim::assets::default_project_root();
    // Measure at once.
    fio_app::clock::set_scripted(0.0);
    let mut world = fio_app::mapview::load_doc(&fio_json::parse(MAP).unwrap()).unwrap();
    let mut screens = GuiScreens::new(&root);
    let mut lights = AuxLights::new();
    let mut sync = |lights: &mut AuxLights, eye: f64, now: f64| {
        screens.sync(&mut world, None, [eye; 3], GUI_DRAW_DISTANCE, now);
        lights.sync(
            &root,
            &mut world,
            None,
            &screens.emitters,
            screens.emitters_version,
            0.0,
        );
    };
    sync(&mut lights, 0.0, 0.0);
    // Where, colour, strength and radius.
    let got: Vec<([f32; 3], [f32; 3], f32, f32)> = lights
        .rows
        .iter()
        .map(|r| ([r[0], r[1], r[2]], [r[4], r[5], r[6]], r[3], r[7]))
        .collect();
    for want in [
        ([0.0, 40.0, 0.0], [1.0, 40.0 / 255.0, 0.0], 1.0, 256.0),
        ([200.0, 40.0, 0.0], [0.2, 0.4, 0.9], 2.5, 90.0),
        // Water, at its surface.
        ([800.0, 48.0, 0.0], [0.1, 0.9, 0.5], 1.0, 256.0),
    ] {
        assert!(got.contains(&want), "{want:?} in {got:?}");
    }
    assert!(
        !got.iter()
            .any(|r| [400.0, 600.0, 1000.0, 1200.0].contains(&r.0[0])),
        "{got:?}"
    );
    let fire = got
        .iter()
        .find(|r| r.0[0] > 1700.0)
        .expect("the picture lights");
    assert!(fire.1[0] > fire.1[1] && fire.1[1] > fire.1[2], "{fire:?}");
    // Nothing changed: nothing to pack again.
    let version = lights.version;
    sync(&mut lights, 50.0, 0.1);
    assert_eq!(lights.version, version);
}

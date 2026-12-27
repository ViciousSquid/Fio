//! The GUI screens of the shipped test maps, as the 3D view finds them:
//! brush GUI faces, Props' model screens, the built-in terminal picture;
//! each baked once it is seen from in front.

use fio_app::gui_screens::{GuiScreens, PictureKey};
use fio_diff::{load_world, workspace_root};

fn screens(map: &str, draw: bool) -> (usize, usize, usize) {
    let root = workspace_root();
    let mut w = load_world(&root.join(map)).unwrap();
    let mut s = GuiScreens::new(&root);
    s.sync(&mut w, None, [0.0; 3], 0.0, 0.0);
    let list = s.screens();
    let own = list.iter().filter(|(k, _, _)| matches!(k, PictureKey::Face(..))).count();
    let terminal = list.iter().filter(|(k, _, _)| *k == PictureKey::Terminal).count();
    // Each screen from 100 units in front of it: drawn, its picture baked.
    let mut baked = 0;
    for (key, c, n) in list.iter().filter(|_| draw) {
        let eye = [c[0] + n[0] * 100.0, c[1] + n[1] * 100.0, c[2] + n[2] * 100.0];
        for _ in 0..8 {
            s.sync(&mut w, None, eye, 0.0, 0.0);
        }
        assert!(s.draws.iter().any(|d| d.picture == *key), "{map}: {key:?} drawn from in front");
        baked += s.uploads.drain(..).filter(|(_, p)| p.w > 0 && p.h > 0).count();
    }
    (own, terminal, baked)
}

#[test]
fn the_gui_test_maps_screens_are_found_and_drawn() {
    for (map, want) in [
        ("maps/gui_control_test.json", 1),
        ("maps/button_test.json", 2),
        ("maps/splitflap_test.json", 3),
        ("maps/Elevator_Test.json", 4),
        // Props showing GUIs on their models' screens.
        ("maps/gui_screens_test.json", 3),
    ] {
        let (own, terminal, baked) = screens(map, true);
        assert_eq!((own, terminal), (want, 0), "{map}");
        assert!(baked >= want, "{map}: {baked} baked");
    }
}

#[test]
fn the_office_terminals_show_the_built_in_picture() {
    let map = "maps/Office_1970s.json";
    let (own, terminal, _) = screens(map, false);
    // As many as the map says: a terminal's model has one screen.
    let w = load_world(&workspace_root().join(map)).unwrap();
    let says = |p: &fio_json::Map| {
        p.get("screen_picture").and_then(fio_json::Value::as_str) == Some("terminal")
    };
    let told = w.things.props.iter().filter(|p| says(p)).count();
    assert!(told > 300 && own > 40, "{told} terminals, {own} others");
    assert_eq!(terminal, told);
}

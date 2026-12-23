//! Faults found by the 4.0 review (REVIEW.md), each shown by a test that
//! failed before it was mended.

use fio_app::gui_screens::GuiScreens;
use fio_diff::{load_world, workspace_root};

/// The app keeps one `GuiScreens` for as long as it runs, over one map after
/// another. Once the second map's screens have been found, a frame in which
/// nothing changed finds nothing to do: no screen is worked out again and
/// nothing is handed to the renderer anew.
#[test]
fn the_screens_of_a_second_map_settle_as_those_of_the_first() {
    let root = workspace_root().join("..");
    let mut first = load_world(&root.join("maps/gui_control_test.json")).unwrap();
    let mut second = load_world(&root.join("maps/button_test.json")).unwrap();
    let mut s = GuiScreens::new(&root);
    let far = [1.0e6; 3];
    let settles = |s: &mut GuiScreens, w: &mut fio_world::World, what: &str| {
        for _ in 0..3 {
            s.sync(w, None, far, 0.0, 0.0);
        }
        let at = s.verts_version;
        for _ in 0..3 {
            s.sync(w, None, far, 0.0, 0.0);
        }
        assert_eq!(
            s.verts_version, at,
            "{what}: nothing changed, yet the screens were worked out again"
        );
    };
    settles(&mut s, &mut first, "the first map");
    settles(&mut s, &mut second, "the second map");
}

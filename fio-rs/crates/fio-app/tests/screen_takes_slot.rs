//! A Prop that takes the place of one that was removed shows its screen
//! where it is, not where the one before it stood.

use fio_app::gui_screens::GuiScreens;
use fio_app::scene::Scene;
use fio_diff::{load_world, workspace_root};
use fio_world::World;

/// A frame of the editor: where each screen is shown.
fn frame(w: &mut World, scene: &mut Scene, s: &mut GuiScreens) -> Vec<[f64; 3]> {
    scene.sync(w, &[]);
    scene.sync_entities(w, None, [0.0; 3]);
    s.pose(w, &scene.entities);
    s.sync(w, None, [0.0; 3], 0.0, 0.0);
    let mut at: Vec<_> = s.screens().into_iter().map(|(_, c, _)| c).collect();
    at.sort_by(|a, b| a.partial_cmp(b).unwrap());
    at
}

#[test]
fn a_prop_in_a_removed_ones_slot_shows_its_screen_where_it_is() {
    let root = workspace_root().join("..");
    let mut w = load_world(&root.join("maps/gui_screens_test.json")).unwrap();
    let (mut scene, mut s) = (Scene::new(), GuiScreens::new(&root));
    for _ in 0..3 {
        frame(&mut w, &mut scene, &mut s);
    }
    let props: Vec<_> = (0..w.things.len())
        .filter(|&r| w.things.props[r].contains_key(fio_sim::gui::LAYOUTS_KEY))
        .map(|r| w.things.handle(r))
        .collect();
    assert!(!props.is_empty(), "a Prop with a screen");
    for old in props {
        let had = s.screens().len();
        let mut rec = w.remove_thing(old).unwrap();
        frame(&mut w, &mut scene, &mut s);
        assert!(s.screens().len() < had, "its screen is gone with it");
        rec.insert("pos", fio_json::parse("[1000,300,-700]").unwrap());
        let new = w.add_thing(rec);
        assert_eq!(new.slot, old.slot, "it takes the slot");
        let kept = frame(&mut w, &mut scene, &mut s);
        let (mut t, mut f) = (Scene::new(), GuiScreens::new(&root));
        for _ in 0..2 {
            frame(&mut w, &mut t, &mut f);
        }
        let afresh = frame(&mut w, &mut t, &mut f);
        assert_eq!(kept, afresh, "the frame it comes");
        assert_eq!(frame(&mut w, &mut scene, &mut s), afresh, "and after");
    }
}

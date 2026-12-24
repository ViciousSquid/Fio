//! Big World seen from overhead: what is live, the tiers, how far the
//! player sees and how high the camera floats follow their screen, after
//! `plugins/bigworld/tests/test_bigworld_overhead_fit.py`.

use fio_sim::gui_runtime::ViewShape;
use fio_sim::play_camera::CameraMode;
use fio_sim::session::PlaySession;
use fio_world::World;

/// A speaker every 512 units, the start in the middle; Big World's
/// activation radius, if it is there.
fn play(radius: Option<f64>) -> (World, PlaySession) {
    let mut t = vec![
        r#"{"type":"playerstart","pos":[0,48,0],"properties":{"name":"Start","id":"start","primary":true,"angle":90}}"#.to_string(),
    ];
    for x in -10..10 {
        for z in -10..10 {
            let at = [x, z].map(|c| c * 512 + 256);
            t.push(format!(
                r#"{{"type":"speaker","pos":[{},0,{}],"properties":{{"name":"{x},{z}","id":"{x},{z}"}}}}"#,
                at[0], at[1]
            ));
        }
    }
    if let Some(r) = radius {
        t.push(format!(
            r#"{{"type":"bigworld","pos":[0,0,0],"properties":{{"id":"bw","enabled":true,"activation_radius":{r},"deactivation_radius":{}}}}}"#,
            r + 256.0
        ));
    }
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[16384,16,16384],"id":"floor"}}],"things":[{}]}}"#,
        t.join(",")
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    s.tick_on(&mut w);
    (w, s)
}

fn screen(s: &mut PlaySession, place: usize, aspect: f64) {
    s.set_gui_view(
        place,
        ViewShape {
            aspect,
            ..Default::default()
        },
    );
}

/// What is asked of the player at `place`: activation, deactivation, limit.
fn radii(s: &PlaySession, place: usize) -> [f64; 3] {
    let b = s.streaming.as_ref().unwrap();
    let (a, d) = b.cells.radii(place);
    [a, d, b.view_limit(place)]
}

/// The tier of the speaker in this cell; `None` when it is parked.
fn tier(w: &World, x: i32, z: i32) -> Option<i64> {
    let name = format!("{x},{z}");
    let r = (0..w.things.len())
        .find(|&r| *w.things.names[r] == *name)
        .unwrap();
    (!w.things.hidden(r)).then(|| i64::from(w.things.tier[r]))
}

fn tiers(w: &World) -> Vec<Option<i64>> {
    (-10..10)
        .flat_map(|x| (-10..10).map(move |z| (x, z)))
        .map(|(x, z)| tier(w, x, z))
        .collect()
}

const OWN: [f64; 3] = [2048.0, 2304.0, 2048.0];

#[test]
fn the_world_is_fitted_to_an_overhead_screen_and_back() {
    let (mut w, mut s) = play(Some(2048.0));
    assert_eq!(radii(&s, 0), OWN);
    let first = tiers(&w);
    s.set_camera_mode(CameraMode::ThirdPerson);
    s.tick_on(&mut w);
    assert_eq!((radii(&s, 0), tiers(&w)), (OWN, first.clone()));

    // A square screen: 800 each way, its corners 1131 off.
    screen(&mut s, 0, 1.0);
    s.set_camera_mode(CameraMode::Overhead);
    s.tick_on(&mut w);
    assert_eq!(radii(&s, 0), [1408.0, 1664.0, 2112.0]);
    // Cells 0..=2 are within 1408 at once; the deactivation radius (1664)
    // keeps cell 3, live before.
    assert_eq!(
        [0, 1, 2, 3, 4].map(|x| tier(&w, x, 0)),
        [Some(0), Some(0), Some(0), Some(1), None]
    );

    // Wide: near is the screen's box, the rest that is live is active.
    screen(&mut s, 0, 16.0 / 9.0);
    s.tick_on(&mut w);
    assert_eq!(radii(&s, 0), [1920.0, 2176.0, 2496.0]);
    assert_eq!(
        s.streaming.as_ref().unwrap().tiers.bands(0).near_rect,
        Some([1664.0, 1024.0])
    );
    assert_eq!((tier(&w, 3, 0), tier(&w, 0, 3)), (Some(0), Some(1)));

    // Never more than the map's own; the camera sees to its edge.
    screen(&mut s, 0, 4.0);
    s.tick_on(&mut w);
    assert_eq!(radii(&s, 0), [2048.0, 2304.0, 2240.0]);

    s.set_camera_mode(CameraMode::FirstPerson);
    s.tick_on(&mut w);
    assert_eq!((radii(&s, 0), tiers(&w)), (OWN, first));
}

#[test]
fn it_follows_the_player_between_cells() {
    let (mut w, mut s) = play(Some(2048.0));
    screen(&mut s, 0, 1.0);
    s.players[0].body.pos.x = 20.0;
    s.set_camera_mode(CameraMode::Overhead);
    s.tick_on(&mut w);
    let live = |w: &World| (tier(w, 3, 0), tier(w, -4, 0));
    assert_eq!(live(&w), (Some(1), Some(1)));
    // Within the same cell: -1536 falls out of the deactivation radius
    // (1664) at 128.
    s.players[0].body.pos.x = 140.0;
    s.tick_on(&mut w);
    assert_eq!(live(&w), (Some(1), Some(1)), "not yet 256 on");
    s.players[0].body.pos.x = 300.0;
    s.tick_on(&mut w);
    assert_eq!(live(&w), (Some(1), None), "256 on: worked out again");

    // The tiers alone: -1536 comes into the wide screen's box (1664) at 128.
    let (mut w, mut s) = play(Some(2048.0));
    s.players[0].body.pos.x = 250.0;
    s.set_camera_mode(CameraMode::Overhead);
    s.tick_on(&mut w);
    assert_eq!(tier(&w, -4, 0), Some(1));
    s.players[0].body.pos.x = 125.0;
    s.tick_on(&mut w);
    assert_eq!(tier(&w, -4, 0), Some(1), "not yet 128 on");
    s.players[0].body.pos.x = 115.0;
    s.tick_on(&mut w);
    assert_eq!(tier(&w, -4, 0), Some(0));
}

#[test]
fn each_player_has_a_screen_of_their_own() {
    let (mut w, mut s) = play(Some(2048.0));
    s.add_player(&w).unwrap();
    screen(&mut s, 1, 8.0 / 9.0);
    s.players[0].body.pos.x = -4000.0;
    s.players[1].body.pos.x = 2600.0;
    s.tick_on(&mut w);
    let wide = tiers(&w);
    s.change_camera_of(1, CameraMode::Overhead, 0.0);
    for _ in 0..3 {
        s.tick_on(&mut w);
    }
    assert_eq!(
        (radii(&s, 0), radii(&s, 1)),
        (OWN, [1344.0, 1600.0, 2048.0])
    );
    // Round the first all is as it was; round the second, their box.
    let now = tiers(&w);
    assert_eq!(now[..100], wide[..100]);
    assert_eq!(
        (tier(&w, 5, 0), tier(&w, 7, 0), tier(&w, 5, 4)),
        (Some(0), Some(1), None)
    );
    // They leave, and what they saw with them.
    assert!(s.remove_player(&mut w, 1));
    s.tick_on(&mut w);
    assert_eq!((radii(&s, 0), radii(&s, 1)), (OWN, OWN));
    assert_eq!(tier(&w, 5, 0), None);
}

#[test]
fn a_save_made_from_overhead_is_fitted_as_it_loads() {
    let (mut w, mut s) = play(Some(2048.0));
    s.set_camera_mode(CameraMode::Overhead);
    s.tick_on(&mut w);
    let saved = s.capture_save(&w, "m", "now");
    let plan = fio_format::savegame::plan(saved, None, "m", false).unwrap();
    let (mut w2, mut s2) = play(Some(2048.0));
    s2.restore_save(&mut w2, plan);
    assert_eq!(radii(&s2, 0), [1920.0, 2176.0, 2496.0]);
    assert_eq!(tiers(&w2), tiers(&w));
}

#[test]
fn the_camera_is_held_under_the_activation_radius() {
    for (radius, height) in [(None, 800.0), (Some(2048.0), 800.0), (Some(600.0), 600.0)] {
        let (w, mut s) = play(radius);
        let eye = s.render_eye().pos[1] - s.players[0].body.view_height();
        s.set_camera_mode(CameraMode::Overhead);
        s.place_camera(&w);
        assert_eq!(s.overhead_height(), height);
        assert!((s.view().eye.pos[1] - eye - height).abs() < 1e-6);
    }
}

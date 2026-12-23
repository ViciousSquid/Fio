//! A cutscene has the 3D view for as long as it plays.

use fio_sim::session::PlaySession;
use fio_world::World;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

fn play(map: &str) -> (World, PlaySession) {
    let mut w = World::from_level(&fio_json::parse(map).unwrap()).unwrap();
    let s = PlaySession::start_in(&mut w, &root()).unwrap();
    (w, s)
}

fn run(s: &mut PlaySession, w: &mut World, ticks: usize) {
    for _ in 0..ticks {
        s.tick_on(w);
    }
    s.place_camera(w);
}

fn near(a: [f64; 3], b: [f64; 3], by: f64) -> bool {
    (0..3).all(|i| (a[i] - b[i]).abs() < by)
}

#[test]
fn the_showcase_is_seen_by_its_camera_then_by_the_player() {
    let (mut w, mut s) = play(&std::fs::read_to_string(root().join("maps/_SHOWCASE.json")).unwrap());
    let player = s.render_eye().pos;
    run(&mut s, &mut w, 1);
    // Its first keyframe: place, and yaw and pitch from X (degrees).
    let eye = s.view().eye;
    assert!(near(eye.pos, [-2089.1, 188.1, -1054.9], 10.0), "{eye:?}");
    let (yaw, pitch) = ((-692.25f64).to_radians(), 6.45f64.to_radians());
    let dir = [yaw.cos() * pitch.cos(), pitch.sin(), yaw.sin() * pitch.cos()];
    assert!(near(eye.dir(), dir, 0.05), "{:?} {dir:?}", eye.dir());
    // It moves on between ticks as well, and the player stands still.
    run(&mut s, &mut w, 299);
    assert!(near(s.view().eye.pos, [-996.1, 322.5, -452.4], 30.0), "{:?}", s.view());
    let a = s.view().eye.pos;
    s.advance(&mut w, 0.5 / 60.0, Default::default());
    s.place_camera(&w);
    assert_ne!(s.view().eye.pos, a);
    assert!(near(s.render_eye().pos, player, 1.0));
    // And gives the view back.
    run(&mut s, &mut w, 60 * 40);
    assert!(!s.cutscene.active());
    assert_eq!(s.view().eye.pos, s.render_eye().pos);
}

#[test]
fn a_camera_on_a_path_looks_along_it() {
    let (mut w, mut s) = play(
        r#"{"version":5,"brushes":[{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}],"things":[
        {"type":"playerstart","pos":[0,48,0],"properties":{"type":"playerstart","name":"Start","id":"start","primary":true},
         "io_connections":[{"output":"OnPlayerSpawn","target":"cam","target_id":"cam","input":"Start"}]},
        {"type":"logic_camera","pos":[0,200,0],"properties":{"type":"logic_camera","name":"cam","id":"cam","path_target":"A","speed":100,"look_ahead":true}},
        {"type":"pathnode","pos":[0,200,0],"properties":{"type":"pathnode","id":"a","name":"A","next_node":"B"}},
        {"type":"pathnode","pos":[1000,200,0],"properties":{"type":"pathnode","id":"b","name":"B"}}]}"#,
    );
    run(&mut s, &mut w, 60);
    assert!(s.cutscene.active());
    let eye = s.view().eye;
    assert!(eye.pos[0] > 50.0 && eye.pos[1] == 200.0 && eye.pos[2].abs() < 1e-6, "{eye:?}");
    assert!(near(eye.dir(), [1.0, 0.0, 0.0], 0.01), "{:?}", eye.dir());
}

/// The player stands in the shot (Rust only), faded where the camera is in
/// their face, and not where the LogicCamera says so.
#[test]
fn a_cutscene_sees_the_player_where_they_stand() {
    let map = |more: &str| {
        format!(
            r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}}],"things":[
            {{"type":"playerstart","pos":[0,48,0],"properties":{{"type":"playerstart","name":"Start","id":"start","primary":true}},
             "io_connections":[{{"output":"OnPlayerSpawn","target":"cam","target_id":"cam","input":"Start"}}]}},
            {{"type":"logic_camera","pos":[0,200,0],"properties":{{"type":"logic_camera","name":"cam","id":"cam","path_target":"A","speed":100{more}}}}},
            {{"type":"pathnode","pos":[0,200,500],"properties":{{"type":"pathnode","id":"a","name":"A","next_node":"B"}}}},
            {{"type":"pathnode","pos":[1000,200,500],"properties":{{"type":"pathnode","id":"b","name":"B"}}}}]}}"#
        )
    };
    let (mut w, mut s) = play(&map(""));
    run(&mut s, &mut w, 30);
    assert!(s.cutscene.active());
    let (seen, stands) = (s.view().body.expect("in the shot"), s.render_eye().pos);
    assert!((seen.pos[0] - stands[0]).abs() < 1.0 && (seen.pos[2] - stands[2]).abs() < 1.0, "{seen:?} {stands:?}");
    assert_eq!(seen.alpha, 1.0);
    // Over: First Person has nobody in it again.
    run(&mut s, &mut w, 60 * 20);
    assert!(!s.cutscene.active());
    assert_eq!(s.view().body, None);
    for off in ["false", "\"off\""] {
        let (mut w, mut s) = play(&map(&format!(r#","show_player":{off}"#)));
        run(&mut s, &mut w, 30);
        assert!(s.cutscene.active() && s.view().body.is_none(), "{off}");
    }
}

use fio_sim::session::PlaySession;
use fio_world::World;

/// A door by the player is shown by a wire: it has no row in the grid until
/// the tick ends. (With three movers or more a move looks at those near.)
#[test]
fn a_door_shown_beside_the_player_does_not_stop_the_game() {
    let door = |id: &str, x: i32, z: i32, more: &str| {
        format!(
            r#",{{"id":"{id}","name":"{id}","pos":[{x},50,{z}],"size":[64,96,64],"is_door":true{more}}}"#
        )
    };
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"id":"floor","pos":[0,-8,0],"size":[4096,16,4096]}}{}{}{}{}],
          "things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"id":"start","primary":true}}}}]}}"#,
        door("shown", 0, 40, r#","hidden":true"#),
        door("a", 900, 0, ""),
        door("b", 900, 300, ""),
        door("c", 900, 600, "")
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    for t in 0..120 {
        if t == 30 {
            s.fire_input(&mut w, "shown", "Show", "");
        }
        s.tick_on(&mut w);
    }
}

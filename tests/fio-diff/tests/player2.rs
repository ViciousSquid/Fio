//! A second player in Play (split screen): goes through portals alone, rides a
//! lift, sets triggers off, dies, and is put back by a save. (More of players:
//! `fio-sim/tests/players.rs`.)

use fio_diff::load_world_doc;
use fio_physics::Player;
use fio_sim::input::PlayerInput;
use fio_sim::PlaySession;
use fio_world::World;

/// A floor, the PlayerStart at the origin facing +z, and `brushes`, `things`.
fn level(brushes: &str, things: &str) -> World {
    let text = format!(
        r#"{{"version": 5, "brushes": [
            {{"id": "floor", "name": "Floor", "pos": [0, -8, 0], "size": [4096, 16, 4096]}}{brushes}],
          "things": [{{"type": "playerstart", "pos": [0, 40, 0],
            "properties": {{"type": "playerstart", "name": "Start", "id": "start", "angle": -90, "primary": true}},
            "io_connections": []}}{things}]}}"#
    );
    load_world_doc(&fio_json::parse_bytes(text.as_bytes()).unwrap()).unwrap()
}

fn portal(name: &str, pos: [i32; 3], target: &str, rotation: [i32; 3]) -> String {
    format!(
        r#", {{"type": "portal", "pos": {pos:?}, "properties": {{"type": "portal", "name": "{name}", "id": "{name}",
            "portal_target": "{target}", "width": 200, "height": 256, "rotation": {rotation:?}, "active": true,
            "portal_direction": "both"}}, "io_connections": []}}"#
    )
}

fn walk(world: &mut World, s: &mut PlaySession, ticks: usize, move_z: f64) {
    s.set_input(1, PlayerInput { move_z, ..Default::default() });
    for _ in 0..ticks {
        s.step(world, &Default::default());
        s.step_monster_ai(world);
    }
}

fn two(s: &PlaySession) -> &Player {
    &s.players[1].body
}

#[test]
fn it_goes_through_portals_alone() {
    let things = portal("In", [0, 128, 200], "Out", [180, 0, 0]) + &portal("Out", [-900, 128, -300], "In", [90, 0, 0]);
    let mut world = level("", &things);
    let mut s = PlaySession::start(&mut world).unwrap();
    s.add_player(&world).unwrap();
    walk(&mut world, &mut s, 110, 1.0);
    assert!(two(&s).pos.x < -400.0, "out of the other portal: {:?}", two(&s).pos);
    assert_eq!((s.players.body.pos.x, s.players.body.pos.z), (0.0, 0.0));
}

#[test]
fn a_lift_carries_it() {
    let lift = r#", {"id": "lift", "name": "Lift", "pos": [32, 8, 0], "size": [60, 16, 60],
        "is_mover": true, "start_on": true, "move_vec": [0, 200, 0], "speed": 100}"#;
    let mut world = level(lift, "");
    let mut s = PlaySession::start(&mut world).unwrap();
    s.add_player(&world).unwrap();
    walk(&mut world, &mut s, 90, 0.0);
    let feet = two(&s).pos.y - two(&s).half.y;
    let top = s.gameplay.state.movers.movers[0].pos[1] as f32 + 8.0;
    assert!(top > 60.0, "the lift rises: {top}");
    assert!((feet - top).abs() < 3.0, "feet {feet}, lift {top}");
}

#[test]
fn triggers_act_on_it_and_a_save_keeps_it() {
    let trigger = r#", {"id": "trap", "name": "Trap", "pos": [32, 64, 300], "size": [200, 128, 200],
        "is_trigger": true, "trigger_type": "Multiple", "trigger_action": "hurt", "hurt_amount": 40,
        "trigger_poll_interval": 0.25}"#;
    let mut world = level(trigger, "");
    let mut s = PlaySession::start(&mut world).unwrap();
    s.add_player(&world).unwrap();
    let health = s.player_health();
    walk(&mut world, &mut s, 90, 1.0);
    let hurt = s.players[1].vitals.health;
    assert!(hurt < 100.0 && hurt > 0.0, "{hurt}");
    let at = two(&s).pos;
    let saved = s.capture_save(&world, "m", "now");
    walk(&mut world, &mut s, 200, 0.0);
    assert!(s.players[1].vitals.dead);
    assert_eq!(s.player_health(), health, "Player 1 is unhurt");
    let plan = fio_format::savegame::plan(saved, None, "m", false).unwrap();
    s.restore_save(&mut world, plan);
    let p = &s.players[1];
    assert_eq!((p.body.pos, p.vitals.health, p.vitals.dead), (at, hurt, false));
}

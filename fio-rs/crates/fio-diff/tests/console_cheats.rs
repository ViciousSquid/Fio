//! The console's Play cheats, as the console (or a map's logic_command)
//! sets them: MonsterTest's PlayerStart runs `notarget` through a
//! logic_command, and with it on its monsters never attack.

use fio_diff::{load_world, workspace_root};
use fio_sim::input::TickInput;
use fio_sim::PlaySession;

fn run(notarget: bool, ticks: u64) -> (f64, Vec<String>) {
    let mut world = load_world(&workspace_root().join("../maps/MonsterTest.json")).unwrap();
    let mut s = PlaySession::start(&mut world).expect("MonsterTest has a PlayerStart");
    // Every monster awake, beside the player.
    let p = s.players.body.pos;
    let monsters: Vec<_> =
        (0..world.things.len()).filter(|&r| &*world.things.kind[r] == "monster").map(|r| world.things.handle(r)).collect();
    for (i, &h) in monsters.iter().enumerate() {
        let at = fio_math::DVec3::new(p.x as f64 + 70.0 + 10.0 * i as f64, p.y as f64, p.z as f64);
        world.set_thing_pos(h, at);
        world.set_thing_property(h, "awake", fio_json::Value::Bool(true));
    }
    let mut frame = fio_sim::publish::Frame::default();
    let mut queued = Vec::new();
    for _ in 0..ticks {
        s.step(&mut world, &TickInput::default());
        PlaySession::publish(&world, Some(&s), &mut frame);
        s.step_monster_ai(&mut world);
        // The console takes what map logic queued (the app runs it then).
        queued.append(&mut s.gameplay.state.console_commands);
        s.players.vitals.notarget = notarget;
    }
    (s.player_health(), queued)
}

#[test]
fn map_logic_queues_notarget_for_the_console() {
    let (_, queued) = run(false, 30);
    assert_eq!(queued, ["notarget"]);
}

#[test]
fn with_notarget_on_no_monster_hurts_the_player() {
    let ticks = 60 * 30;
    let (hurt, _) = run(false, ticks);
    let (spared, _) = run(true, ticks);
    assert!(hurt < 100.0, "without notarget MonsterTest's monsters should attack the standing player (health {hurt})");
    assert_eq!(spared, 100.0, "notarget on: the player was hurt");
}

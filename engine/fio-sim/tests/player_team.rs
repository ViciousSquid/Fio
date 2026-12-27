//! Monsters of team "player", the player's allies, and non-hostile ones
//! (Rust only; PARITY.md, "The player's team"). A floor, the player at the
//! origin facing -z, and monsters about.

use fio_ai::constants::ALERT_ICON_SEEN;
use fio_json::Value;
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::{Handle, World};

fn monster(name: &str, at: [i32; 2], more: &str) -> String {
    format!(
        r#"{{"type":"monster","pos":[{},96,{}],"properties":{{"id":"{name}","name":"{name}","health":100,"damage":20,"sprite_width":128,"sprite_height":192,"wake_on_sight":false{more}}}}}"#,
        at[0], at[1]
    )
}

fn play(things: &[String]) -> (World, PlaySession) {
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}}],"things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"name":"Start","primary":true,"angle":90,"starting_weapon":"gun1"}}}},{{"type":"path_node","pos":[600,96,900],"properties":{{"id":"n1","name":"N1"}}}},{}]}}"#,
        things.join(",")
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let s = PlaySession::start(&mut w).unwrap();
    (w, s)
}

fn run(s: &mut PlaySession, w: &mut World, ticks: usize) {
    for _ in 0..ticks {
        s.step(w, &TickInput::default());
        s.step_monster_ai(w);
    }
}

fn at(w: &World, name: &str) -> Handle {
    let t = &w.things;
    let row = (0..t.len()).find(|&r| t.props[r].get("name").and_then(Value::as_str) == Some(name));
    t.handle(row.expect(name))
}
fn health(w: &World, name: &str) -> i64 {
    let r = w.things.row(at(w, name)).unwrap();
    fio_ai::props::py_int(w.things.props[r].get("health").unwrap()).unwrap()
}
fn has(w: &World, name: &str, key: &str) -> bool {
    let r = w.things.row(at(w, name)).unwrap();
    fio_ai::props::truthy(&w.things.props[r], key)
}
fn pos(w: &World, name: &str) -> [f64; 3] {
    w.things.pos[w.things.row(at(w, name)).unwrap()].to_array()
}
/// Along the ground.
fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

const ALLY: &str = r#","team":"player""#;

/// It stands beside the player, by the dense pass and by the per-monster
/// one, and neither attacks nor announces him.
#[test]
fn an_ally_leaves_the_player_alone() {
    for kind in ["", r#","monster_type":"flying""#] {
        let (mut w, mut s) = play(&[monster("A", [300, 0], &format!("{ALLY}{kind}"))]);
        let from = pos(&w, "A");
        for _ in 0..300 {
            run(&mut s, &mut w, 1);
            assert!(!has(&w, "A", "is_shooting") && !has(&w, "A", "alert_icon"));
            assert!(!s.monsters.ai.states[&at(&w, "A")].in_sight);
        }
        assert_eq!(s.players.vitals.health, 100.0);
        assert_eq!(s.monsters.combat.projectiles.len(), 0);
        assert!(apart(from, pos(&w, "A")) < 1.0);
    }
}

/// It fights a monster of a team and one of none, though the latter is
/// after the player only; when they are dead it goes back to its post.
#[test]
fn an_ally_fights_who_hunts_the_player_and_goes_home() {
    for foe in ["", r#","team":"1""#] {
        let (mut w, mut s) = play(&[
            monster("A", [300, 0], &format!(r#"{ALLY},"health":1000"#)),
            monster("B", [900, 0], foe),
        ]);
        let post = pos(&w, "A");
        let mut farthest = 0.0f64;
        for _ in 0..1200 {
            run(&mut s, &mut w, 1);
            farthest = farthest.max(apart(post, pos(&w, "A")));
        }
        assert!(has(&w, "B", "dead"), "foe {foe:?}");
        assert!(farthest > 100.0, "it went for it: {farthest}");
        run(&mut s, &mut w, 600);
        assert!(apart(post, pos(&w, "A")) < 48.0, "home again");
        assert!(!has(&w, "A", "alert_icon"));
    }
}

/// Asleep, it wakes at an enemy and not at the player.
#[test]
fn an_ally_wakes_when_it_sees_an_enemy() {
    let sleeper =
        monster("A", [300, 0], ALLY).replace(r#""wake_on_sight":false"#, r#""wake_on_sight":true"#);
    let (mut w, mut s) = play(&[
        sleeper.clone(),
        monster("N", [400, 200], r#","non_hostile":true"#),
    ]);
    run(&mut s, &mut w, 60);
    assert!(!has(&w, "A", "awake"));
    let (mut w, mut s) = play(&[sleeper, monster("B", [900, 0], "")]);
    run(&mut s, &mut w, 4);
    assert!(has(&w, "A", "awake"));
}

/// The player's shot passes an ally and strikes who stands behind it.
#[test]
fn the_players_shot_does_not_hurt_an_ally() {
    let (mut w, mut s) = play(&[
        monster("A", [0, -300], &format!(r#"{ALLY},"triggered":true"#)),
        monster("B", [0, -500], r#","triggered":true"#),
    ]);
    run(&mut s, &mut w, 30);
    let shot = TickInput {
        shoot: true,
        ..Default::default()
    };
    s.step(&mut w, &shot);
    assert_eq!(s.players.arms.shots, 1);
    assert_eq!((health(&w, "A"), health(&w, "B")), (100, 75));
}

/// An ally's projectile flies through the player to its enemy.
#[test]
fn an_allys_projectile_does_not_hurt_the_player() {
    let (mut w, mut s) = play(&[
        monster(
            "A",
            [-400, 0],
            &format!(r#"{ALLY},"monster_type":"flying""#),
        ),
        monster("B", [500, 0], r#","health":60,"disabled":true"#),
    ]);
    run(&mut s, &mut w, 400);
    assert!(health(&w, "B") < 60, "it was shot at");
    assert_eq!(s.players.vitals.health, 100.0);
}

/// `SetTarget` names whom an ally fights, whoever that is, or where it goes.
#[test]
fn set_target_overrides_an_allys_choice() {
    let (mut w, mut s) = play(&[
        monster("A", [300, 0], ALLY),
        monster("Near", [500, 0], r#","triggered":true"#),
        monster("N", [900, 100], r#","non_hostile":true"#),
    ]);
    let order = |w: &mut World, to: &str| {
        let a = at(w, "A");
        w.set_thing_property(a, "target_name", Value::Str(to.into()));
    };
    order(&mut w, "N");
    run(&mut s, &mut w, 900);
    assert!(has(&w, "N", "dead"));
    // Then its own enemies again.
    run(&mut s, &mut w, 900);
    assert!(has(&w, "Near", "dead"));
    order(&mut w, "N1");
    run(&mut s, &mut w, 900);
    assert!(apart(pos(&w, "A"), pos(&w, "N1")) < 200.0);
    assert!(!has(&w, "A", "is_shooting"));
    assert_eq!(s.players.vitals.health, 100.0);
}

/// A non-hostile monster of no team, a neutral NPC: nobody of team 1, the
/// player's team or no team goes for it, and hurt by a monster it does not
/// fight back. It patrols all the while.
#[test]
fn a_non_hostile_monster_of_no_team_is_left_alone() {
    let npc = |more: &str| monster("N", [500, 500], &format!(r#","non_hostile":true{more}"#));
    for side in ["", r#","team":"1""#, ALLY] {
        let (mut w, mut s) = play(&[npc(""), monster("M", [900, 900], side)]);
        run(&mut s, &mut w, 300);
        let (n, m) = (at(&w, "N"), at(&w, "M"));
        assert_eq!(health(&w, "N"), 100, "{side:?}");
        assert_ne!(s.monsters.ai.enemy_of(&w, m), Some(n), "{side:?}");
        assert_eq!(s.monsters.ai.enemy_of(&w, n), None);
    }
    // Hurt: an enemy's crossfire, aimed at the player through it.
    let (mut w, mut s) = play(&[
        monster("N", [300, 0], r#","non_hostile":true,"health":1000"#),
        monster("M", [600, 0], ""),
    ]);
    run(&mut s, &mut w, 300);
    assert!(health(&w, "N") < 1000, "it was hurt");
    assert_eq!(health(&w, "M"), 100, "and did not fight back");
    assert!(!has(&w, "N", "is_shooting"));
    let icon = w.things.props[w.things.row(at(&w, "N")).unwrap()]
        .get("alert_icon")
        .cloned();
    assert_ne!(icon, Some(Value::Int(ALERT_ICON_SEEN)));
    // And it patrols.
    let (mut w, mut s) = play(&[npc(
        r#","patrol":true,"patrol_target":"N1","patrol_mode":"once""#,
    )]);
    let from = pos(&w, "N");
    run(&mut s, &mut w, 300);
    assert!(apart(from, pos(&w, "N")) > 60.0);
    assert_eq!(s.players.vitals.health, 100.0);
}

/// One of an enemy team that only runs, as with a flag in its hand, is an
/// enemy still: to an ally as to anybody else.
#[test]
fn an_ally_does_not_let_a_running_enemy_pass() {
    for (runner, guard) in [(r#","team":"1""#, ALLY), (ALLY, r#","team":"1""#)] {
        let run_on = format!(r#"{runner},"non_hostile":true,"walk_to":"3000 0 1200""#);
        let (mut w, mut s) = play(&[
            monster("R", [-600, 1200], &run_on),
            monster("G", [300, 1700], guard),
        ]);
        run(&mut s, &mut w, 400);
        assert!(health(&w, "R") < 100, "{guard}");
    }
}

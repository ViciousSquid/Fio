//! Sml health: five more, up to 1.2 times the maximum, and what is over the
//! maximum goes again, one a second (Rust only).

use fio_json::Value;
use fio_sim::input::TickInput;
use fio_sim::session::{PlaySession, TICK_DT};
use fio_world::World;

fn pickup(name: &str, x: i32, kind: &str, more: &str) -> String {
    format!(
        r#"{{"type":"prop_physics","pos":[{x},40,0],"properties":{{"id":"{name}","name":"{name}","render_mode":"billboard","physics_enabled":false,"collect_enabled":true,"collect_activation":"walk_over","collect_type":"{kind}"{more}}}}}"#
    )
}
fn sml(name: &str, x: i32) -> String {
    pickup(name, x, "sml_health", "")
}
fn monster(x: i32, more: &str) -> String {
    format!(
        r#"{{"type":"monster","pos":[{x},96,0],"properties":{{"type":"monster","id":"m","name":"M","health":100,"damage":0,"sprite_width":128,"sprite_height":192,"wake_on_sight":false,"non_hostile":true{more}}}}}"#
    )
}
const TAKES: &str = r#","takes_health":true"#;

fn world(things: &[String]) -> World {
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}}],"things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"name":"Start","primary":true,"angle":90}}}},{}]}}"#,
        things.join(",")
    );
    World::from_level(&fio_json::parse(&doc).unwrap()).unwrap()
}
fn play(things: &[String]) -> (World, PlaySession) {
    let mut w = world(things);
    let mut s = PlaySession::start(&mut w).unwrap();
    // (Onto the floor, and away from what lies at the start.)
    run(&mut s, &mut w, 1);
    (w, s)
}
fn run(s: &mut PlaySession, w: &mut World, ticks: usize) {
    for _ in 0..ticks {
        s.step(w, &TickInput::default());
        s.step_monster_ai(w);
    }
}
fn seconds(n: f64) -> usize {
    (n / TICK_DT).round() as usize
}
fn put(s: &mut PlaySession, place: usize, x: f32) {
    s.players[place].body.pos.x = x;
    s.players[place].body.pos.z = 0.0;
}
fn get(w: &World, name: &str, key: &str) -> Option<Value> {
    let t = &w.things;
    let is = |r: &usize| t.props[*r].get("name").and_then(Value::as_str) == Some(name);
    t.props[(0..t.len()).find(is).unwrap()].get(key).cloned()
}
fn has(w: &World) -> i64 {
    get(w, "M", "health").unwrap().as_i64().unwrap()
}
fn gone(w: &World, name: &str) -> bool {
    get(w, name, "collect_collected") == Some(Value::Bool(true))
}
#[test]
fn five_more_over_the_maximum_but_not_over_120() {
    let row: Vec<String> = (0..6)
        .map(|i| sml(&format!("S{i}"), 400 + 200 * i))
        .collect();
    let (mut w, mut s) = play(&row);
    s.players.vitals.health = 50.0;
    let mut takes = |s: &mut PlaySession, i: usize, from: f64| {
        s.players.vitals.health = from;
        put(s, 0, 400.0 + 200.0 * i as f32);
        run(s, &mut w, 1);
        (s.player_health(), gone(&w, &format!("S{i}")))
    };
    assert_eq!(takes(&mut s, 0, 50.0), (55.0, true));
    assert_eq!(takes(&mut s, 1, 98.0), (103.0, true));
    assert_eq!(takes(&mut s, 2, 100.0), (105.0, true));
    assert_eq!(takes(&mut s, 3, 119.0), (120.0, true));
    assert_eq!(takes(&mut s, 4, 120.0), (120.0, false), "left lying");
    // Room for it again, a second later: it need not be stepped off.
    run(&mut s, &mut w, seconds(1.0));
    assert!(gone(&w, "S4"));
    assert_eq!(s.player_health(), 120.0);
}

#[test]
fn it_counts_down_to_the_maximum_a_second_after_the_last() {
    let (mut w, mut s) = play(&[sml("A", 400), sml("B", 800)]);
    put(&mut s, 0, 400.0);
    run(&mut s, &mut w, 1);
    assert_eq!(s.player_health(), 105.0);
    run(&mut s, &mut w, seconds(1.0) - 1);
    assert_eq!(s.player_health(), 105.0, "not yet a second");
    run(&mut s, &mut w, 1);
    assert_eq!(s.player_health(), 104.0);
    // Another half a second later: a whole second from there.
    run(&mut s, &mut w, seconds(0.5));
    put(&mut s, 0, 800.0);
    run(&mut s, &mut w, 1);
    assert_eq!(s.player_health(), 109.0);
    run(&mut s, &mut w, seconds(1.0) - 1);
    assert_eq!(s.player_health(), 109.0);
    run(&mut s, &mut w, 1);
    assert_eq!(s.player_health(), 108.0);
    run(&mut s, &mut w, seconds(7.0));
    assert_eq!(s.player_health(), 101.0);
    run(&mut s, &mut w, seconds(5.0));
    assert_eq!(s.player_health(), 100.0, "never below it");
    s.players.vitals.health = 60.0;
    run(&mut s, &mut w, seconds(3.0));
    assert_eq!(s.player_health(), 60.0);
}

/// The other health stops at the maximum, and what is too much is lost; who
/// has all their health leaves it (owner, 2026-12-29), and over the maximum
/// it lowers nothing.
#[test]
fn med_health_is_for_who_needs_it() {
    let med = |n: &str, x| pickup(n, x, "health", r#","collect_value":50"#);
    let row = [med("A", 400), med("B", 600), med("C", 800), med("D", 1000)];
    let (mut w, mut s) = play(&row);
    for (name, x, from, want, takes) in [
        ("A", 400.0, 20.0, 70.0, true),
        ("B", 600.0, 99.0, 100.0, true),
        ("C", 800.0, 100.0, 100.0, false),
        ("D", 1000.0, 113.0, 113.0, false),
    ] {
        put(&mut s, 0, x);
        s.players.vitals.health = from;
        run(&mut s, &mut w, 1);
        assert_eq!((s.player_health(), gone(&w, name)), (want, takes), "{name}");
    }
    // Nor does the console's `give` lower it.
    s.give_player(&mut w, 0, "health", 25).unwrap();
    assert_eq!(s.player_health(), 113.0);
}

/// Each has their own, and it is no hit.
#[test]
fn two_players_and_what_is_seen_of_it() {
    let (mut w, mut s) = play(&[sml("A", 400), sml("B", 800)]);
    s.add_player(&w).unwrap();
    s.show_hurt(&w, true);
    put(&mut s, 0, -900.0);
    put(&mut s, 1, 400.0);
    run(&mut s, &mut w, seconds(0.5));
    put(&mut s, 0, 800.0);
    run(&mut s, &mut w, seconds(0.75));
    let now = |s: &PlaySession| [0, 1].map(|i| s.players[i].vitals.health);
    assert_eq!(now(&s), [105.0, 104.0]);
    run(&mut s, &mut w, seconds(10.0));
    assert_eq!(now(&s), [100.0, 100.0]);
    assert_eq!(s.hurt_numbers.shown().count(), 0);
}

/// Over the maximum, and the part of a second, outlast a save: the loaded game
/// goes on tick for tick as the one it was made of.
#[test]
fn a_save_keeps_it() {
    let things = [
        sml("A", 400),
        sml("B", 1000),
        sml("C", -400),
        monster(420, TAKES),
    ];
    let (mut w, mut s) = play(&things);
    s.add_player(&w).unwrap();
    put(&mut s, 1, 1000.0);
    run(&mut s, &mut w, seconds(0.3));
    assert_eq!((s.players[1].vitals.health, has(&w)), (105.0, 105));
    put(&mut s, 0, -400.0);
    run(&mut s, &mut w, seconds(1.75));
    let (mut w2, mut s2) = {
        let save = s.capture_save(&w, "m", "now");
        let (mut w2, mut s2) = play(&things);
        s2.add_player(&w2).unwrap();
        let plan = fio_format::savegame::plan(save, None, "m", false).expect("accepted");
        s2.restore_save(&mut w2, plan);
        (w2, s2)
    };
    let goes = |s: &mut PlaySession, w: &mut World| {
        (0..seconds(6.0))
            .map(|_| {
                let now = (
                    s.players[0].vitals.health,
                    s.players[1].vitals.health,
                    has(w),
                );
                run(s, w, 1);
                now
            })
            .collect::<Vec<_>>()
    };
    let (on, again) = (goes(&mut s, &mut w), goes(&mut s2, &mut w2));
    assert!(
        on[0].0 > 100.0 && on[0].1 > 100.0 && on[0].2 > 100,
        "{:?}",
        on[0]
    );
    assert_eq!(on.iter().zip(&again).position(|(a, b)| a != b), None);
    assert_eq!(on.last(), Some(&(100.0, 100.0, 100)));
}

/// A bot takes it whole or hurt, up to 120 of the 100 it began with, comes
/// down again, and leaves the other kind while it is over.
#[test]
fn a_monster_that_collects_health_takes_it_as_well() {
    let med = pickup("Med", 430, "health", r#","collect_value":50"#);
    let mut things: Vec<String> = (0..5).map(|i| sml(&format!("S{i}"), 400 + i)).collect();
    things.extend([monster(420, TAKES), med]);
    let (mut w, mut s) = play(&things);
    run(&mut s, &mut w, 10);
    assert_eq!(has(&w), 120);
    let left = (0..5).filter(|i| !gone(&w, &format!("S{i}"))).count();
    assert_eq!(left, 1, "no room for the fifth");
    assert!(!gone(&w, "Med"));
    // The fifth a second later; then it goes down, and stays at 100.
    run(&mut s, &mut w, seconds(1.0));
    assert_eq!(has(&w), 120);
    run(&mut s, &mut w, seconds(10.0));
    assert_eq!(has(&w), 110);
    run(&mut s, &mut w, seconds(20.0));
    assert_eq!(has(&w), 100);
    assert!(!gone(&w, "Med"));
    s.fire_input(&mut w, "M", "SetHealth", "30");
    run(&mut s, &mut w, 2);
    assert_eq!((has(&w), gone(&w, "Med")), (80, true));
    // One that is given more by a wire keeps it, as before.
    s.fire_input(&mut w, "M", "SetHealth", "300");
    run(&mut s, &mut w, seconds(3.0));
    assert_eq!(has(&w), 300);
    // One that does not collect health leaves it.
    let (mut w, mut s) = play(&[sml("A", 420), monster(420, "")]);
    run(&mut s, &mut w, 5);
    assert_eq!((has(&w), gone(&w, "A")), (100, false));
}

/// It comes back as the other kind does: only if it is to, after 20 seconds
/// unless it says otherwise.
#[test]
fn it_respawns_as_med_health_does() {
    let back = |kind| pickup("A", 400, kind, r#","collect_respawns":true"#);
    for kind in ["health", "sml_health"] {
        let (mut w, mut s) = play(&[back(kind)]);
        s.players.vitals.health = 50.0;
        put(&mut s, 0, 400.0);
        run(&mut s, &mut w, 1);
        put(&mut s, 0, 0.0);
        run(&mut s, &mut w, seconds(19.9));
        assert!(gone(&w, "A"), "{kind}");
        run(&mut s, &mut w, seconds(0.2));
        assert!(!gone(&w, "A"), "{kind}");
    }
}

/// A map from before it: the pickup is what it was, word for word.
#[test]
fn an_old_map_is_the_same() {
    let old = pickup(
        "A",
        400,
        "health",
        r#","collect_value":25,"sprite_path":"assets/sprites/health.png""#,
    );
    let w = world(&[old]);
    let (kind, picture) = (get(&w, "A", "collect_type"), get(&w, "A", "sprite_path"));
    assert_eq!(kind, Some(Value::Str("health".into())));
    assert_eq!(
        picture,
        Some(Value::Str("assets/sprites/health.png".into()))
    );
    assert_eq!(get(&w, "A", "collect_value"), Some(Value::Int(25)));
}

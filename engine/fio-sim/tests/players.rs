//! Several players in one session (Rust only; PARITY.md, "Split screen and
//! Player 2"): what each system does with two and with three of them. A
//! floor, the start at the origin facing -z, and what each test adds.

use fio_json::Value;
use fio_sim::input::{Action, Actions, PlayerInput, TickInput};
use fio_sim::players::MAX_PLAYERS;
use fio_sim::session::PlaySession;
use fio_world::{Handle, World};

/// `n` players; `brushes` and `things` are JSON objects.
fn play(n: usize, brushes: &[&str], things: &[&str]) -> (World, PlaySession) {
    let mut b = vec![r#"{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}"#];
    b.extend(brushes);
    let mut t = vec![
        r#"{"type":"playerstart","pos":[0,48,0],"properties":{"name":"Start","id":"start","primary":true,"angle":90,"starting_weapon":"gun1"}}"#,
        r#"{"type":"path_node","pos":[-2000,96,-2000],"properties":{"id":"n1","name":"N1"}}"#,
    ];
    t.extend(things);
    let doc = format!(
        r#"{{"version":5,"brushes":[{}],"things":[{}]}}"#,
        b.join(","),
        t.join(",")
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    for _ in 1..n {
        s.add_player(&w).unwrap();
    }
    (w, s)
}

fn put(s: &mut PlaySession, place: usize, x: f32, z: f32) {
    let p = &mut s.players[place].body;
    (p.pos.x, p.pos.z) = (x, z);
}

fn does(actions: &[Action]) -> PlayerInput {
    PlayerInput {
        actions: actions.iter().fold(Actions::NONE, |all, &a| all.with(a)),
        ..Default::default()
    }
}

fn run(s: &mut PlaySession, w: &mut World, ticks: usize) {
    for _ in 0..ticks {
        s.tick_on(w);
    }
}

fn at(w: &World, name: &str) -> Handle {
    let t = &w.things;
    let row = (0..t.len()).find(|&r| t.props[r].get("name").and_then(Value::as_str) == Some(name));
    t.handle(row.expect(name))
}
fn prop(w: &World, name: &str, key: &str) -> f64 {
    let r = w.things.row(at(w, name)).unwrap();
    w.things.props[r].get(key).and_then(Value::as_f64).unwrap()
}
fn health(s: &PlaySession) -> Vec<f64> {
    s.players.iter().map(|p| p.vitals.health).collect()
}
fn door(s: &PlaySession) -> u8 {
    s.gameplay.state.movers.doors[0].code
}

/// A monster that shoots; `more` properties, each led by a comma.
fn monster(x: i32, z: i32, more: &str) -> String {
    format!(
        r#"{{"type":"monster","pos":[{x},96,{z}],"properties":{{"id":"M","name":"M","health":1000,"damage":5,"sprite_width":128,"sprite_height":192,"wake_on_sight":true{more}}}}}"#
    )
}
fn pickup(name: &str, x: i32, z: i32, rest: &str) -> String {
    format!(
        r#"{{"type":"prop_physics","pos":[{x},48,{z}],"properties":{{"name":"{name}","render_mode":"billboard","collect_enabled":true,"collect_activation":"walk_over",{rest}}}}}"#
    )
}
fn portal(name: &str, x: i32, target: &str, turned: i32) -> String {
    format!(
        r#"{{"type":"portal","pos":[{x},128,-200],"properties":{{"type":"portal","name":"{name}","id":"{name}","portal_target":"{target}","width":200,"height":256,"rotation":[{turned},0,0],"active":true,"portal_direction":"both"}}}}"#
    )
}

#[test]
fn players_come_and_go_and_keep_their_ids() {
    let (mut w, mut s) = play(3, &[], &[]);
    let ids: Vec<u32> = s.players.iter().map(|p| p.id).collect();
    assert_eq!((ids[0], ids.len()), (1, 3));
    // Side by side, each with what the start gives.
    let xs: Vec<f32> = s.players.iter().map(|p| p.body.pos.x).collect();
    assert_eq!(xs, [0.0, 32.0, 64.0]);
    assert!(s.players.iter().all(|p| p.arms.active_id() == Some("gun1")));
    assert!(s.remove_player(&mut w, 1));
    assert_eq!(s.players[1].id, ids[2]);
    let new = s.add_player(&w).unwrap();
    assert!(!ids.contains(&new), "an id is given once");
    while s.add_player(&w).is_some() {}
    assert_eq!(s.players.len(), MAX_PLAYERS);
    while s.remove_player(&mut w, 1) {}
    assert!(!s.remove_player(&mut w, 0), "the last one stays");
    run(&mut s, &mut w, 2);
}

#[test]
fn each_walks_and_turns_by_their_own_input() {
    let (mut w, mut s) = play(3, &[], &[]);
    let angle = s.players[0].body.angle;
    s.set_input(
        1,
        PlayerInput {
            move_z: 1.0,
            ..Default::default()
        },
    );
    s.set_input(
        2,
        PlayerInput {
            turn: (1.0, 0.0),
            ..does(&[Action::Crouch])
        },
    );
    s.players[0].input.look(10.0, 0.0);
    run(&mut s, &mut w, 60);
    let p = |i: usize| &s.players[i].body;
    assert_eq!((p(0).pos.z, p(2).pos.z), (0.0, 0.0));
    assert!(p(1).pos.z < -100.0, "{:?}", p(1).pos);
    assert!((angle - p(0).angle - 0.02).abs() < 1e-9);
    assert!((angle - p(2).angle - 1.0).abs() < 1e-9);
    assert!(p(2).ducked && !p(0).ducked && !p(1).ducked);
}

/// It goes for the nearest; when that one dies, for the next.
#[test]
fn a_monster_goes_for_the_nearest_and_turns_when_they_die() {
    for kind in ["", r#","monster_type":"flying""#] {
        let m = monster(0, -700, kind);
        let (mut w, mut s) = play(3, &[], &[&m]);
        put(&mut s, 0, -600.0, 0.0);
        put(&mut s, 1, 0.0, -300.0);
        put(&mut s, 2, 600.0, 0.0);
        run(&mut s, &mut w, 240);
        let h = health(&s);
        assert!(h[1] < 100.0, "{kind} {h:?}");
        assert_eq!((h[0], h[2]), (100.0, 100.0), "{kind}");
        s.players[1].vitals.health = 0.0;
        run(&mut s, &mut w, 2);
        assert!(s.players[1].vitals.dead && !s.players.all_dead());
        put(&mut s, 2, 300.0, -500.0);
        run(&mut s, &mut w, 400);
        let h = health(&s);
        assert!(h[2] < 100.0, "{kind} {h:?}");
        assert_eq!((h[0], h[1]), (100.0, 0.0), "{kind}");
    }
}

/// Of two as near as each other it stays with the one it has; notarget and
/// a wall take a player off its mind.
#[test]
fn a_monster_does_not_dither() {
    let m = monster(0, -600, r#","wake_on_sight":false"#);
    let (mut w, mut s) = play(2, &[], &[&m]);
    let after = |s: &PlaySession, w: &World| s.monsters.ai.quarry(at(w, "M"));
    let ids = [s.players[0].id, s.players[1].id];
    put(&mut s, 0, -200.0, -300.0);
    put(&mut s, 1, 210.0, -300.0);
    run(&mut s, &mut w, 4);
    assert_eq!(after(&s, &w), Some(ids[0]));
    for i in 0..60 {
        let [x, _, z] = w.things.pos[w.things.row(at(&w, "M")).unwrap()].to_array();
        let (x, z) = (x as f32, z as f32);
        let nudge = if i % 2 == 0 { 10.0 } else { -10.0 };
        put(&mut s, 0, x - 200.0 - nudge, z + 300.0);
        put(&mut s, 1, x + 200.0 - nudge, z + 300.0);
        run(&mut s, &mut w, 2);
        assert_eq!(after(&s, &w), Some(ids[0]), "{i}");
    }
    s.players[0].vitals.notarget = true;
    run(&mut s, &mut w, 4);
    assert_eq!(after(&s, &w), Some(ids[1]));

    let wall = r#"{"pos":[-300,128,-400],"size":[500,256,16],"id":"wall"}"#;
    let (mut w, mut s) = play(2, &[wall], &[&m]);
    put(&mut s, 0, -200.0, -300.0);
    put(&mut s, 1, 300.0, -100.0);
    run(&mut s, &mut w, 2);
    assert_eq!(after(&s, &w), Some(s.players[1].id), "the one it can see");
}

/// `OnSeePlayer` carries who was seen, and an input for the player falls on
/// them.
#[test]
fn an_output_carries_which_player() {
    let far = r#"{"name":"T","id":"T","pos":[3000,64,3000],"size":[64,64,64],"is_trigger":true,"trigger_type":"Multiple"}"#;
    let m = monster(0, -900, "").replace(
        r#""properties""#,
        r#""io_connections":[{"output":"OnSeePlayer","target":"T","input":"Teleport","parameter":"N1","delay":0.2,"fire_once":true}],"properties""#,
    );
    let (mut w, mut s) = play(3, &[far], &[&m]);
    put(&mut s, 1, 0.0, -500.0);
    run(&mut s, &mut w, 40);
    assert_eq!(s.players[1].body.pos.x, -2000.0);
    assert_eq!(
        (s.players[0].body.pos.x, s.players[2].body.pos.x),
        (0.0, 64.0)
    );
}

/// Each in a trigger is hurt by it, and what it does is done to who set it
/// off.
#[test]
fn a_trigger_acts_on_who_is_in_it() {
    let brush = |name: &str, x: i32, rest: &str| {
        format!(
            r#"{{"name":"{name}","id":"{name}","pos":[{x},64,-300],"size":[100,128,100],"is_trigger":true,"trigger_type":"Multiple",{rest}}}"#
        )
    };
    let hurt = brush(
        "H",
        0,
        r#""trigger_action":"hurt","hurt_amount":10,"trigger_poll_interval":0.25"#,
    );
    let teleport = brush(
        "P",
        300,
        r#""trigger_action":"teleport","target_node":"N1","trigger_poll_interval":0.25"#,
    );
    let (mut w, mut s) = play(3, &[&hurt, &teleport], &[]);
    put(&mut s, 1, 0.0, -300.0);
    put(&mut s, 2, 300.0, -300.0);
    run(&mut s, &mut w, 20);
    let first = health(&s);
    assert!(
        first[1] < 100.0 && first[0] == 100.0 && first[2] == 100.0,
        "{first:?}"
    );
    assert_eq!(s.players[2].body.pos.x, -2000.0);
    assert_eq!(s.players[0].body.pos.x, 0.0);
    // A second one in it is on their own time.
    put(&mut s, 0, 10.0, -300.0);
    run(&mut s, &mut w, 20);
    let h = health(&s);
    assert!(h[0] < 100.0 && h[1] < first[1] && h[2] == 100.0, "{h:?}");
}

/// A pickup is whoever's touched it; two at once, the first in the list's.
#[test]
fn a_pickup_goes_to_who_touches_it() {
    let red = pickup(
        "K",
        300,
        -300,
        r#""collect_type":"key","collect_key_name":"red_key""#,
    );
    let gun = pickup(
        "G",
        -300,
        -300,
        r#""collect_type":"item","collect_item":"gun2""#,
    );
    let ammo = pickup("A", 0, -600, r#""collect_type":"ammo","collect_value":7"#);
    let (mut w, mut s) = play(3, &[], &[&red, &gun, &ammo]);
    let ammo = s.players[0].arms.ammo;
    put(&mut s, 1, 300.0, -300.0);
    put(&mut s, 2, -300.0, -300.0);
    run(&mut s, &mut w, 1);
    let keys: Vec<bool> = s
        .players
        .iter()
        .map(|p| p.keys.contains("red_key"))
        .collect();
    assert_eq!(keys, [false, true, false]);
    let guns: Vec<bool> = s.players.iter().map(|p| p.arms.weapons[1]).collect();
    assert_eq!(guns, [false, false, true]);
    assert!(s.players[2].hud.hud_message.contains("Collected"));
    assert!(s.players[0].hud.hud_message.is_empty());
    put(&mut s, 1, 5.0, -600.0);
    put(&mut s, 2, 0.0, -600.0);
    let gun_ammo = s.players[2].arms.ammo;
    run(&mut s, &mut w, 2);
    assert_eq!(s.players[1].arms.ammo, ammo + 7);
    assert_eq!(s.players[2].arms.ammo, gun_ammo);
}

/// The door opens to who has its key, not to a friend of theirs.
#[test]
fn a_key_opens_a_door_for_who_has_it() {
    let gate = r#"{"name":"gate","id":"gate","pos":[0,88,-60],"size":[256,176,8],"is_door":true,"door_needs_key":true,"door_key_name":"red_key"}"#;
    let (mut w, mut s) = play(2, &[gate], &[]);
    s.players[1].keys.insert("red_key".into());
    run(&mut s, &mut w, 2);
    assert_eq!(s.players[0].hud.hud_message, "Need");
    assert_eq!(s.players[1].hud.hud_message, "[RMB] Use");
    s.players[0].input.press(Action::Use);
    run(&mut s, &mut w, 2);
    assert_eq!(door(&s), fio_sim::movers::CLOSED);
    s.players[1].input.press(Action::Use);
    run(&mut s, &mut w, 2);
    assert_ne!(door(&s), fio_sim::movers::CLOSED);
}

/// Two doors, far apart, that are one door: each opens and closes the other
/// (a portal stands in each). With a player at either, whoever presses, and
/// whenever, the leaves stay in step, and the second press does nothing.
#[test]
fn two_players_at_doors_that_are_one_door() {
    use fio_sim::movers::{CLOSED, OPEN};
    let leaf = |name: &str, other: &str, x: i32, side: &str| {
        let to = |out: &str, input: &str| {
            format!(
                r#"{{"output":"{out}","target":"{other}","input":"{input}","parameter":"","delay":0,"fire_once":false}}"#
            )
        };
        format!(
            r#"{{"name":"{name}","id":"{name}","pos":[{x},60,-120],"size":[92,120,3],"is_door":true,"door_mode":"swing","door_swing_angle":92,"door_swing_side":"{side}","door_speed":140,"open_time":1,"io_connections":[{},{}]}}"#,
            to("OnOpen", "Open"),
            to("OnClose", "Close")
        )
    };
    let west = leaf("west", "east", -1500, "Positive");
    let east = leaf("east", "west", 1500, "Negative");
    // Who presses at which tick; near enough to reach, out of the leaf's way.
    for presses in [
        vec![(0, 0)],
        vec![(1, 0)],
        vec![(0, 0), (1, 0)],
        vec![(0, 0), (1, 1)],
        vec![(1, 0), (0, 10)],
        vec![(0, 0), (1, 50), (0, 70)],
        vec![(0, 0), (1, 130), (0, 131)],
    ] {
        let (mut w, mut s) = play(2, &[&west, &east], &[]);
        put(&mut s, 0, -1590.0, -100.0);
        put(&mut s, 1, 1590.0, -140.0);
        run(&mut s, &mut w, 2);
        let (mut opened, mut was) = (0, CLOSED);
        for tick in 0..600 {
            for &(who, when) in &presses {
                if when == tick {
                    s.players[who].input.press(Action::Use);
                }
            }
            run(&mut s, &mut w, 1);
            let d = &s.gameplay.state.movers.doors;
            assert!(
                (d[0].progress - d[1].progress).abs() < 0.03,
                "{presses:?}, tick {tick}: {} and {}",
                d[0].progress,
                d[1].progress
            );
            if d[0].code == OPEN && was != OPEN {
                opened += 1;
            }
            was = d[0].code;
        }
        let d = &s.gameplay.state.movers.doors;
        assert_eq!((d[0].code, d[1].code), (CLOSED, CLOSED), "{presses:?}");
        assert!((1..=2).contains(&opened), "{presses:?}: opened {opened}");
        if presses.iter().all(|p| p.1 < 60) {
            assert_eq!(opened, 1, "{presses:?}: a second press opens nothing");
        }
    }
}

/// A screen is worked by who aims at it, unlocked by who has its key, and
/// holds only who zoomed to it.
#[test]
fn each_works_screens_by_their_own_aim_and_key() {
    for zoom in [false, true] {
        let panel = format!(
            r#"{{"id":"panel","name":"Panel","pos":[0,88,-80],"size":[160,120,3],"textures":{{"north":"tools/gui.png"}},
            "io_connections":[{{"output":"OnGo","target":"gate","input":"Open","parameter":"","delay":0,"fire_once":false}}],
            "gui_faces":{{"north":{{"size":[512,384],"enabled":true,"zoom":{zoom},"needs_key":true,"key_name":"red_key",
            "elements":[{{"type":"button","name":"Go","rect":[0,0,512,384],"text":"GO","enabled":true}}]}}}}}}"#
        );
        let gate =
            r#"{"name":"gate","id":"gate","pos":[2000,88,0],"size":[256,176,8],"is_door":true}"#;
        let (mut w, mut s) = play(3, &[&panel, gate], &[]);
        // The third looks away.
        s.players[2].body.angle = 0.0;
        s.players[1].keys.insert("red_key".into());
        run(&mut s, &mut w, 2);
        let focused = |s: &PlaySession| [0, 1, 2].map(|i| s.players[i].gui.focus.is_some());
        s.players[0].input.press(Action::Use);
        run(&mut s, &mut w, 2);
        assert_eq!(focused(&s), [false; 3], "locked");
        s.players[1].input.press(Action::Use);
        run(&mut s, &mut w, 2);
        // Unlocked for all: a plain screen is worked by aiming at it.
        assert_eq!(focused(&s), [!zoom, !zoom, false]);
        assert_eq!(door(&s), fio_sim::movers::CLOSED);
        s.players[2].input.press(Action::Use);
        run(&mut s, &mut w, 2);
        assert_eq!(door(&s), fio_sim::movers::CLOSED);
        s.players[1].input.press(Action::Use);
        run(&mut s, &mut w, 40);
        assert_eq!(door(&s) == fio_sim::movers::CLOSED, zoom);
        assert_eq!(focused(&s), [!zoom, true, false]);
        // Zoomed, they stand still; the others do not.
        let from = [0, 1, 2].map(|i| s.players[i].body.pos);
        for i in 0..3 {
            s.set_input(
                i,
                PlayerInput {
                    move_x: 1.0,
                    ..Default::default()
                },
            );
        }
        run(&mut s, &mut w, 20);
        let moved = [0, 1, 2].map(|i| s.players[i].body.pos != from[i]);
        assert_eq!(moved, [true, !zoom, true]);
        // Dead, they let go of it, and come back free.
        s.players[1].vitals.dead = true;
        run(&mut s, &mut w, 2);
        assert!(s.players[1].gui.zoom.is_none());
        let id = s.players[1].id;
        assert!(s.respawn_player(&w, id, None));
        run(&mut s, &mut w, 2);
        let from = s.players[1].body.pos;
        run(&mut s, &mut w, 20);
        assert_ne!(s.players[1].body.pos, from);
    }
}

/// Who watches begins with their eye at a camera for spectators, looking as it
/// does; a map without one has no such place.
#[test]
fn who_watches_begins_at_a_camera_for_spectators() {
    let camera = |tick: bool| {
        format!(
            r#"{{"type":"LogicCamera","pos":[40,300,-60],"properties":{{"type":"logic_camera","name":"c","view_for_spectators":{tick},"rotation":[-30.0,45.0,0.0]}}}}"#
        )
    };
    let (w, s) = play(1, &[], &[&camera(false)]);
    assert_eq!(s.camera_for_spectators(&w), None);
    let (w, mut s) = play(1, &[], &[&camera(true)]);
    let c = s.camera_for_spectators(&w).unwrap();
    assert!(s.respawn_player(&w, 0, Some(([40.0, 300.0, -60.0], Some(c)))));
    let eye = s.eye_now();
    let off = fio_math::DVec3::from(eye.pos).distance(fio_math::DVec3::new(40.0, 300.0, -60.0));
    assert!(off < 1e-3, "{:?}", eye.pos);
    let [x, y, z] = eye.dir();
    assert!(
        (y + 0.5).abs() < 1e-4 && (x - z).abs() < 1e-4 && x > 0.0,
        "{:?}",
        eye.dir()
    );
}

/// Own weapons, own ammunition, own shots; a dead one's trigger is dead.
#[test]
fn each_fires_their_own_weapon() {
    let m = monster(32, -400, r#","triggered":true"#)
        .replace("true,\"triggered\"", "false,\"triggered\"");
    let (mut w, mut s) = play(3, &[], &[&m]);
    for p in s.players.iter_mut() {
        p.arms.ammo = 20;
        p.arms.weapons[1] = true;
    }
    s.players[2].input.select_slot(2);
    run(&mut s, &mut w, 30);
    assert_eq!(s.players[2].arms.active_id(), Some("gun2"));
    assert_eq!(s.players[1].arms.active_id(), Some("gun1"));
    assert!(s.click_of(1) && s.click_of(2));
    run(&mut s, &mut w, 1);
    let shots: Vec<u64> = s.players.iter().map(|p| p.arms.shots).collect();
    assert_eq!(shots, [0, 1, 1]);
    assert!(prop(&w, "M", "health") < 1000.0);
    let ammo: Vec<i64> = s.players.iter().map(|p| p.arms.ammo).collect();
    assert!(ammo[0] == 20 && ammo[1] == 20 && ammo[2] < 20, "{ammo:?}");
    s.players[2].input.press(Action::PrevWeapon);
    run(&mut s, &mut w, 30);
    assert_eq!(s.players[2].arms.active_id(), Some("gun1"));
    s.players[1].vitals.health = 0.0;
    run(&mut s, &mut w, 2);
    s.players[1].input.press(Action::Fire);
    s.set_input(
        1,
        PlayerInput {
            move_z: 1.0,
            ..Default::default()
        },
    );
    let z = s.players[1].body.pos.z;
    run(&mut s, &mut w, 60);
    assert_eq!((s.players[1].arms.shots, s.players[1].body.pos.z), (1, z));
}

/// Players' shots hurt each other only where the primary Player Start says so
/// (`friendly_fire`), set in the editor or, as a word, by the console in Play.
#[test]
fn players_hurt_each_other_only_when_the_player_start_says_so() {
    let word = |s: &str| Some(Value::Str(s.into()));
    let said = [
        (None, false),
        (Some(Value::Bool(false)), false),
        (Some(Value::Bool(true)), true),
        (word("true"), true),
        (word("false"), false),
    ];
    for (says, on) in said {
        for gun in [0, 1] {
            let (mut w, mut s) = play(2, &[], &[]);
            if let Some(says) = &says {
                let start = at(&w, "Start");
                w.set_thing_property(start, fio_sim::game_keys::FRIENDLY_FIRE, says.clone());
            }
            put(&mut s, 1, 0.0, -300.0);
            s.players[0].arms.weapons[gun] = true;
            s.players[0].arms.ammo = 50;
            s.players[0].input.select_slot(gun as u8 + 1);
            run(&mut s, &mut w, 40);
            s.players[0].input.press(Action::Fire);
            run(&mut s, &mut w, 60);
            assert_eq!(s.players[0].arms.shots, 1);
            assert_eq!(health(&s)[0], 100.0);
            assert_eq!(health(&s)[1] < 100.0, on, "gun {gun}: {:?}", health(&s));
        }
    }
}

/// A monster's rocket or bullet hits who is in its way.
#[test]
fn a_monsters_projectile_hits_who_is_in_its_way() {
    let m = monster(0, -900, r#","monster_type":"flying","wake_on_sight":false"#);
    let (mut w, mut s) = play(2, &[], &[&m]);
    // (It is after the first; the second stands between.)
    put(&mut s, 0, 0.0, -100.0);
    put(&mut s, 1, 0.0, 600.0);
    run(&mut s, &mut w, 10);
    while s.monsters.combat.projectiles.len() == 0 {
        run(&mut s, &mut w, 1);
    }
    let shot = s.monsters.combat.projectiles.pos[0];
    let v = s.monsters.combat.projectiles.vel[0];
    let ahead = |k: usize| shot[k] + v[k] * 0.1;
    s.players[1].body.pos = fio_math::Vec3::new(ahead(0), ahead(1), ahead(2));
    run(&mut s, &mut w, 20);
    assert_eq!(health(&s)[0], 100.0);
    assert!(health(&s)[1] < 100.0);
}

/// A saved game keeps what is in the air, with what it does where it lands.
#[test]
fn a_saved_game_keeps_the_shots_in_the_air() {
    let m = monster(0, -900, r#","monster_type":"flying","wake_on_sight":false"#);
    let (mut w, mut s) = play(2, &[], &[&m]);
    put(&mut s, 0, 0.0, -100.0);
    put(&mut s, 1, 600.0, 900.0);
    s.players[1].arms.weapons[2] = true;
    s.players[1].arms.rockets = 9;
    s.players[1].input.select_slot(3);
    run(&mut s, &mut w, 40);
    let rocket = |s: &PlaySession| s.gunfire.armed().iter().flatten().count();
    for _ in 0..200 {
        if s.monsters.combat.projectiles.len() > 1 && rocket(&s) > 0 {
            break;
        }
        s.players[1].input.press(Action::Fire);
        run(&mut s, &mut w, 1);
    }
    let flying = |s: &PlaySession| {
        (
            s.monsters.combat.projectiles.clone(),
            s.gunfire.armed().to_vec(),
            s.monsters.combat.projectile_sprites.clone(),
        )
    };
    let was = flying(&s);
    assert!(was.1.iter().any(|a| a.is_some_and(|a| a.blast[1] > 0.0)));
    let saved = s.capture_save(&w, "m", "now");
    run(&mut s, &mut w, 90);
    assert_ne!(flying(&s), was);
    let plan = fio_format::savegame::plan(saved, None, "m", false).unwrap();
    s.restore_save(&mut w, plan);
    assert_eq!(flying(&s), was);
}

#[test]
fn an_explosion_hurts_everyone_near_it() {
    let barrel = r#"{"type":"prop_physics","pos":[0,0,-300],"properties":{"type":"prop_physics","name":"B","id":"B","explosive":true,"explosive_health":20,"explosion_damage":40,"explosion_radius":200.0,"explosion_force":300.0,"burn_time":0.0,"debris":0,"scorch":false,"io_enabled":true}}"#;
    let (mut w, mut s) = play(3, &[], &[barrel]);
    put(&mut s, 1, -100.0, -300.0);
    put(&mut s, 2, 90.0, -300.0);
    s.fire_input(&mut w, "B", "Explode", "");
    run(&mut s, &mut w, 2);
    let h = health(&s);
    assert_eq!(h[0], 100.0);
    assert!(h[1] < 100.0 && h[2] < 100.0, "{h:?}");
    // Thrown apart.
    let v = |i: usize| s.players[i].body.velocity.x;
    assert!(v(1) < 0.0 && v(2) > 0.0 && v(0) == 0.0);
}

/// Both carry at once, each what they took; one lets go.
#[test]
fn each_carries_their_own() {
    let thing = |name: &str, x: i32| {
        format!(
            r#"{{"type":"prop_physics","pos":[{x},88,-60],"properties":{{"name":"{name}","render_mode":"billboard","sprite_size":[32,32],"carry_enabled":true}}}}"#
        )
    };
    let (a, b) = (thing("A", 0), thing("B", 400));
    let (mut w, mut s) = play(2, &[], &[&a, &b]);
    put(&mut s, 1, 400.0, 0.0);
    s.players[0].input.press(Action::Use);
    s.players[1].input.press(Action::Use);
    run(&mut s, &mut w, 2);
    let held = |s: &PlaySession| [0, 1].map(|i| s.players[i].hands.held_thing());
    assert_eq!(held(&s), [Some(at(&w, "A")), Some(at(&w, "B"))]);
    s.set_input(
        1,
        PlayerInput {
            move_z: 1.0,
            ..Default::default()
        },
    );
    run(&mut s, &mut w, 60);
    let z = |w: &World, name: &str| w.things.pos[w.things.row(at(w, name)).unwrap()].to_array()[2];
    assert!(
        z(&w, "B") < -160.0 && z(&w, "A") > -100.0,
        "{} {}",
        z(&w, "A"),
        z(&w, "B")
    );
    // What one holds the other cannot take.
    put(&mut s, 1, 0.0, 0.0);
    s.players[1].input.press(Action::Use);
    run(&mut s, &mut w, 2);
    assert_eq!(held(&s), [Some(at(&w, "A")), None]);
    // Whoever leaves lets go.
    s.players[1].input.press(Action::Use);
    assert!(s.remove_player(&mut w, 1));
    run(&mut s, &mut w, 2);
}

#[test]
fn a_lift_carries_all_who_stand_on_it() {
    let lift = r#"{"id":"lift","name":"Lift","pos":[32,8,0],"size":[128,16,60],"is_mover":true,"start_on":true,"move_vec":[0,200,0],"speed":100}"#;
    let (mut w, mut s) = play(3, &[lift], &[]);
    run(&mut s, &mut w, 90);
    let top = s.gameplay.state.movers.movers[0].pos[1] as f32 + 8.0;
    assert!(top > 60.0);
    for p in s.players.iter() {
        let feet = p.body.pos.y - p.body.half.y;
        assert!((feet - top).abs() < 3.0, "feet {feet}, lift {top}");
    }
}

#[test]
fn each_goes_through_portals_alone() {
    let (a, b) = (portal("In", 0, "Out", 0), portal("Out", -900, "In", 0));
    let (mut w, mut s) = play(3, &[], &[&a, &b]);
    s.set_input(
        1,
        PlayerInput {
            move_z: 1.0,
            ..Default::default()
        },
    );
    run(&mut s, &mut w, 90);
    assert!(
        s.players[1].body.pos.x < -600.0,
        "{:?}",
        s.players[1].body.pos
    );
    assert_eq!(
        (s.players[0].body.pos.x, s.players[2].body.pos.x),
        (0.0, 64.0)
    );
}

#[test]
fn a_gravity_volume_turns_who_is_in_it() {
    let volume = r#"{"name":"G","id":"G","pos":[0,128,-600],"size":[256,512,256],"is_gravity_volume":true,"gravity_direction":"up"}"#;
    let (mut w, mut s) = play(3, &[volume], &[]);
    put(&mut s, 1, 0.0, -600.0);
    run(&mut s, &mut w, 60);
    let turned = |i: usize| s.players[i].body.gravity_frame.is_some();
    assert_eq!([turned(0), turned(1), turned(2)], [false, true, false]);
    assert!(s.players[1].body.pos.y > 200.0, "it fell up");
}

/// `_aim` and `flat_forward`: who stands on a ceiling shoots, and uses,
/// what is in the middle of their view, not what their angles would point
/// at the right way up.
#[test]
fn who_stands_on_a_ceiling_aims_and_uses_as_they_see() {
    use fio_physics::gravity_frame::{angles_of, flat_forward};
    use fio_sim::combat::aim;
    let volume = r#"{"name":"G","id":"G","pos":[0,128,-600],"size":[256,512,256],"is_gravity_volume":true,"gravity_direction":"up"}"#;
    let ceiling = r#"{"name":"C","id":"C","pos":[0,376,-600],"size":[512,16,512]}"#;
    let gate = r#"{"name":"D","id":"D","pos":[900,88,0],"size":[128,176,8],"is_door":true}"#;
    let button = r#"{"name":"B","id":"B","pos":[60,330,-540],"size":[32,32,32],"is_trigger":true,"trigger_activation":"use","use_radius":200.0,"use_label":"Press","io_connections":[{"output":"OnTrigger","target":"D","input":"Open"}]}"#;
    let target = monster(300, -300, r#","wake_on_sight":false,"triggered":true"#);
    let (mut w, mut s) = play(2, &[volume, ceiling, gate, button], &[&target]);
    put(&mut s, 1, 0.0, -600.0);
    run(&mut s, &mut w, 120);
    let face = |s: &mut PlaySession, at: [f64; 3]| {
        let b = &mut s.players[1].body;
        let eye = aim(b).0;
        let to = [
            at[0] - eye.x as f64,
            at[1] - eye.y as f64,
            at[2] - eye.z as f64,
        ];
        let long = to.iter().map(|v| v * v).sum::<f64>().sqrt();
        let to = to.map(|v| v / long);
        let (angle, pitch) = angles_of(to, b.gravity_frame.as_ref()).unwrap();
        (b.angle, b.pitch) = (angle.unwrap(), pitch);
        to
    };
    // The eye hangs below the feet, and the ray goes where the view does.
    let to = face(&mut s, [300.0, 96.0, -300.0]);
    let b = &s.players[1].body;
    assert!(b.gravity_frame.is_some());
    let (eye, ahead) = aim(b);
    assert!(eye.y < b.pos.y, "{eye:?} {:?}", b.pos);
    for (a, b) in [ahead.x, ahead.y, ahead.z].into_iter().zip(to) {
        assert!((a as f64 - b).abs() < 1e-5, "{ahead:?} {to:?}");
    }
    // Overhead, it is level all the same.
    s.players[1].body.aim_level = true;
    let (eye, ahead) = aim(&s.players[1].body);
    assert!(ahead.y == 0.0 && eye.y > s.players[1].body.pos.y);
    s.players[1].body.aim_level = false;

    s.set_input(1, does(&[Action::Fire]));
    run(&mut s, &mut w, 1);
    s.set_input(1, PlayerInput::default());
    assert!(prop(&w, "M", "health") < 1000.0, "the shot hit it");

    // The button, by the way they face along the ceiling.
    let was = door(&s);
    face(&mut s, [60.0, 330.0, -540.0]);
    s.players[1].body.pitch = 0.0;
    let b = &s.players[1].body;
    let (flat, a) = (flat_forward(b), b.angle);
    assert!(
        flat[0] * a.sin() + flat[2] * a.cos() < 0.5,
        "the frame matters here"
    );
    run(&mut s, &mut w, 1);
    assert_eq!(s.players[1].hud.hud_message, "[RMB] Press");
    s.set_input(1, does(&[Action::Use]));
    run(&mut s, &mut w, 70);
    assert_ne!(door(&s), was, "the button was used");

    // Rolling back out of the volume, the view still leans: so does the shot.
    let b = &mut s.players[1].body;
    (b.gravity_frame, b.view_up) = (None, Some([1.0, 0.0, 0.0]));
    let (eye, _) = aim(b);
    assert!(eye.x > b.pos.x + 1.0 && eye.y == b.pos.y);
}

/// `_awake_near` leaves out Big World's distant tier: still in the live
/// region, but past the activation radius.
#[test]
fn a_distant_monster_does_not_notice_a_death() {
    for (activation, notices) in [(2048.0, true), (512.0, false)] {
        let big = format!(
            r#"{{"type":"BigWorld","pos":[0,0,0],"properties":{{"type":"BigWorld","name":"big","id":"big","activation_radius":{activation:.1},"deactivation_radius":4096.0}}}}"#
        );
        let victim = monster(0, -400, r#","wake_on_sight":false,"triggered":true"#);
        let witness =
            monster(200, -1200, r#","can_hear":false,"speed":0"#).replace(r#""M""#, r#""W""#);
        let (mut w, mut s) = play(1, &[], &[&big, &victim, &witness]);
        s.players[0].vitals.notarget = true;
        // Brought in as the player goes by, and kept as they leave it.
        for z in [-800.0, 0.0] {
            put(&mut s, 0, 0.0, z);
            run(&mut s, &mut w, 5);
        }
        w.set_thing_property(at(&w, "M"), "health", Value::Int(1));
        w.set_thing_property(at(&w, "W"), "awake", Value::Bool(true));
        s.set_input(0, does(&[Action::Fire]));
        let r = w.things.row(at(&w, "W")).unwrap();
        let mut noticed = false;
        for _ in 0..30 {
            run(&mut s, &mut w, 1);
            noticed |= w.things.props[r]
                .get("alert_icon")
                .is_some_and(Value::truthy);
        }
        assert!(prop(&w, "M", "health") <= 0.0);
        let p = &w.things.props[r];
        assert!(!w.things.hidden(r), "not parked");
        assert_eq!(noticed, notices, "activation {activation}: {p:?}");
    }
}

/// The start says so once for each who dies; the game ends for none while
/// one lives.
#[test]
fn a_death_is_one_players_own() {
    let (mut w, mut s) = play(3, &[], &[]);
    for (i, left) in [(1, true), (0, true), (2, false)] {
        s.players[i].vitals.health = 0.0;
        run(&mut s, &mut w, 2);
        assert!(s.players[i].vitals.dead);
        assert_eq!(!s.players.all_dead(), left);
    }
}

#[test]
fn a_save_keeps_every_player() {
    let red = pickup(
        "K",
        300,
        -300,
        r#""collect_type":"key","collect_key_name":"red_key""#,
    );
    let (mut w, mut s) = play(3, &[], &[&red]);
    put(&mut s, 2, 300.0, -300.0);
    s.players[1].arms.weapons[2] = true;
    s.players[1].arms.ammo = 33;
    s.players[1].vitals.health = 40.0;
    s.players[1].vitals.armor = 12.0;
    run(&mut s, &mut w, 3);
    let ids: Vec<u32> = s.players.iter().map(|p| p.id).collect();
    let where_: Vec<_> = s.players.iter().map(|p| p.body.pos).collect();
    let saved = s.capture_save(&w, "m", "now");
    let list = saved.get("players").and_then(Value::as_array).unwrap();
    assert_eq!(list.len(), 3);
    // Python's keys are the first two's still.
    assert!(saved.get("player").is_some() && saved.get("player2").is_some_and(Value::truthy));

    let load = |s: &mut PlaySession, w: &mut World, saved: &fio_json::Map| {
        let plan = fio_format::savegame::plan(saved.clone(), None, "m", false).unwrap();
        s.restore_save(w, plan);
    };
    for p in s.players.iter_mut() {
        p.keys.clear();
        p.arms.ammo = 1;
        p.vitals.health = 0.0;
        p.body.pos.x = 1000.0;
    }
    run(&mut s, &mut w, 4);
    assert!(s.players.all_dead());
    load(&mut s, &mut w, &saved);
    assert_eq!(s.players.iter().map(|p| p.id).collect::<Vec<_>>(), ids);
    assert_eq!(
        s.players.iter().map(|p| p.body.pos).collect::<Vec<_>>(),
        where_
    );
    assert_eq!(health(&s), [100.0, 40.0, 100.0]);
    assert!(s.players.iter().all(|p| !p.vitals.dead));
    let two = &s.players[1];
    assert_eq!(
        (two.arms.ammo, two.arms.weapons[2], two.vitals.armor),
        (33, true, 12.0)
    );
    let keys: Vec<bool> = s
        .players
        .iter()
        .map(|p| p.keys.contains("red_key"))
        .collect();
    assert_eq!(keys, [false, false, true]);
    run(&mut s, &mut w, 5);

    // Into a session of one: the first is as saved, nobody is added.
    let (mut w1, mut alone) = play(1, &[], &[&red]);
    load(&mut alone, &mut w1, &saved);
    assert_eq!(alone.players.len(), 1);
    assert_eq!(alone.players[0].body.pos, where_[0]);
    // A save from before the list: the second's body and health.
    let mut old = saved.clone();
    old.remove("players");
    s.players[1].vitals.health = 99.0;
    s.players[1].body.pos.x = 1000.0;
    load(&mut s, &mut w, &old);
    assert_eq!(s.players[1].body.pos, where_[1]);
    assert_eq!(s.players[1].vitals.health, 40.0);
    // Alone, a save has no list.
    let saved = alone.capture_save(&w1, "m", "now");
    assert!(saved.get("players").is_none());
}

/// Big World: what is near any of them is there.
#[test]
fn the_world_is_there_round_every_player() {
    let switch = r#"{"type":"bigworld","pos":[0,0,0],"properties":{"id":"bw","enabled":true,"activation_radius":1000,"deactivation_radius":1400}}"#;
    let box_at = |x: i32| format!(r#"{{"pos":[{x},32,-600],"size":[64,64,64],"id":"b{x}"}}"#);
    let (near, far, nowhere) = (box_at(0), box_at(20000), box_at(-20000));
    let (mut w, mut s) = play(2, &[&near, &far, &nowhere], &[switch]);
    assert!(s.streaming.is_some());
    let there = |w: &World| [1, 2, 3].map(|r| !w.brushes.hidden(r));
    run(&mut s, &mut w, 2);
    assert_eq!(there(&w), [true, false, false]);
    put(&mut s, 1, 20000.0, 0.0);
    run(&mut s, &mut w, 2);
    assert_eq!(there(&w), [true, true, false]);
    put(&mut s, 0, 40000.0, 0.0);
    run(&mut s, &mut w, 2);
    assert_eq!(there(&w), [false, true, false]);
    assert!(s.remove_player(&mut w, 1));
    run(&mut s, &mut w, 2);
    assert_eq!(there(&w), [false, false, false]);
}

/// The outcome is the list's order's, whatever the number of cores.
#[test]
fn the_core_count_changes_nothing() {
    let crowd: Vec<String> = (0..60)
        .map(|i| {
            let (x, z) = ((i % 10) * 200 - 900, -(i / 10) * 200 - 600);
            let kind = if i % 3 == 0 {
                r#","monster_type":"flying""#
            } else {
                ""
            };
            monster(x, z, kind).replace(r#""M""#, &format!(r#""M{i}""#))
        })
        .collect();
    let crowd: Vec<&str> = crowd.iter().map(String::as_str).collect();
    let trace = |threads: usize| {
        fio_par::with_threads(threads, || {
            let (mut w, mut s) = play(3, &[], &crowd);
            for i in 0..300 {
                let place = i % 3;
                s.players[place].input.look(7.0, 0.0);
                s.click_of(place);
                s.set_input(
                    place,
                    PlayerInput {
                        move_x: 1.0,
                        move_z: 0.5,
                        ..Default::default()
                    },
                );
                s.tick_on(&mut w);
            }
            let players: Vec<_> = s
                .players
                .iter()
                .map(|p| (p.body.pos, p.vitals.health, p.arms.ammo, p.vitals.hits))
                .collect();
            let rows = 0..w.things.len();
            let things: Vec<_> = rows.map(|r| w.things.pos[r].to_array()).collect();
            format!(
                "{players:?} {things:?} {:?}",
                s.monsters.combat.projectiles.pos
            )
        })
    };
    let one = trace(1);
    assert_eq!(one, trace(1));
    assert_eq!(one, trace(4));
}

/// The oldest form of a tick's input is the first player's.
#[test]
fn the_traces_input_is_the_first_players() {
    let (mut w, mut s) = play(2, &[], &[]);
    let shoot = TickInput {
        shoot: true,
        ..Default::default()
    };
    s.step(&mut w, &shoot);
    assert_eq!((s.players[0].arms.shots, s.players[1].arms.shots), (1, 0));
}

/// A monster that fights nobody and is told to walk somewhere goes there: a
/// body on the way does not stop it, nor the player it would see beyond that
/// and then follow for ever.
#[test]
fn one_that_fights_nobody_walks_where_it_was_told_past_a_body_and_the_player() {
    let m = monster(
        0,
        -900,
        r#","monster_type":"human","awake":true,"non_hostile":true,"walk_to":"700 96 -900""#,
    );
    let body = monster(0, -600, r#","monster_type":"human","non_hostile":true"#)
        .replace(r#""M""#, r#""B""#);
    let (mut w, mut s) = play(1, &[], &[&m, &body]);
    w.set_thing_property(at(&w, "B"), "_kill", Value::Bool(true));
    // (Once there it is free to go and look at the body.)
    let there = |w: &World| {
        let p = w.things.pos[w.things.row(at(w, "M")).unwrap()];
        (p.x - 700.0).abs() < 40.0 && (p.z + 900.0).abs() < 40.0
    };
    for _ in 0..600 {
        run(&mut s, &mut w, 1);
        if there(&w) {
            return;
        }
    }
    panic!("it never got there");
}

/// `notarget` is for the player: two monsters of different teams fight on.
#[test]
fn monsters_that_ignore_the_player_still_fight_each_other() {
    let of = |id: &str, x, team: &str| {
        monster(
            x,
            -600,
            &format!(r#","monster_type":"human","awake":true,"team":"{team}""#),
        )
        .replace(r#""M""#, &format!(r#""{id}""#))
    };
    let (mut w, mut s) = play(1, &[], &[&of("A", -200, "red"), &of("B", 200, "blue")]);
    s.players[0].vitals.notarget = true;
    run(&mut s, &mut w, 600);
    let left = |id| {
        w.things.props[w.things.row(at(&w, id)).unwrap()]
            .get("health")
            .and_then(|v| v.as_f64())
            .unwrap()
    };
    assert!(
        left("A") < 1000.0 && left("B") < 1000.0,
        "{} {}",
        left("A"),
        left("B")
    );
    assert_eq!(health(&s)[0], 100.0);
}

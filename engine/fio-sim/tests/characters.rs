//! Who a player is by the map's word (`fio_sim::character`), and how a flyer
//! moves. A floor with a ceiling 600 over it.

use fio_json::Value;
use fio_sim::input::{Action, PlayerInput};
use fio_sim::session::PlaySession;
use fio_world::World;

fn play(who: &str) -> (World, PlaySession) {
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}},{{"pos":[0,608,0],"size":[8192,16,8192],"id":"top"}}],"things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"id":"start","name":"Start","primary":true,"angle":90,"character":"{who}"}}}}]}}"#
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let s = PlaySession::start(&mut w).unwrap();
    (w, s)
}

fn run(w: &mut World, s: &mut PlaySession, ticks: usize, does: Option<Action>, ahead: f64) {
    for _ in 0..ticks {
        let mut held = PlayerInput {
            move_z: ahead,
            ..Default::default()
        };
        if let Some(a) = does {
            held.actions.set(a, true);
        }
        s.set_input(0, held);
        s.tick_on(w);
    }
}

fn height(s: &PlaySession) -> f64 {
    f64::from(s.players[0].body.pos.y)
}

fn say(w: &mut World, who: &str) {
    let h = w.things.handle(0);
    w.set_thing_property(h, "character", Value::Str(who.into()));
}

#[test]
fn a_flyer_goes_where_it_looks_and_stays_there() {
    let (mut w, mut s) = play("Red flyer");
    let floor = height(&s);
    run(&mut w, &mut s, 60, Some(Action::Jump), 0.0);
    run(&mut w, &mut s, 120, None, 0.0);
    let up = height(&s);
    assert!(up > floor + 100.0, "{up}");
    run(&mut w, &mut s, 120, None, 0.0);
    assert!((height(&s) - up).abs() < 1.0, "nothing pulls it down");
    // Looking down and going forward takes it down; the floor stops it.
    s.players[0].body.pitch = -0.7;
    run(&mut w, &mut s, 30, None, 1.0);
    assert!(height(&s) < up - 10.0);
    s.players[0].body.pitch = 1.2;
    run(&mut w, &mut s, 900, None, 1.0);
    assert!(height(&s) < 600.0, "the ceiling stops it");
}

#[test]
fn it_falls_when_it_is_no_flyer_any_more_or_dead() {
    for dead in [false, true] {
        let (mut w, mut s) = play("Blue flyer");
        let floor = height(&s);
        run(&mut w, &mut s, 60, Some(Action::Jump), 0.0);
        assert!(s.players[0].body.flies && height(&s) > floor + 60.0);
        match dead {
            true => s.players[0].vitals.dead = true,
            false => say(&mut w, "Marine"),
        }
        run(&mut w, &mut s, 5, None, 0.0);
        assert!(!s.players[0].body.flies);
        if !dead {
            run(&mut w, &mut s, 240, None, 0.0);
            assert!((height(&s) - floor).abs() < 4.0, "{} {floor}", height(&s));
        }
    }
}

/// A flyer shoots from its mouth whatever map it is in: with nothing in hand
/// and in the pistol's slot, for nothing, and more slowly than a rocket.
#[test]
fn a_flyer_shoots_from_its_mouth() {
    let shots = |s: &PlaySession| s.monsters.combat.projectiles.len();
    let (mut w, mut s) = play("Red flyer");
    run(&mut w, &mut s, 2, None, 0.0);
    assert!(s.click(), "with nothing in hand");
    run(&mut w, &mut s, 1, None, 0.0);
    assert_eq!((shots(&s), s.players[0].arms.ammo), (1, 0));
    let v = s.monsters.combat.projectiles.vel[0].map(f64::from);
    assert!((v.iter().map(|v| v * v).sum::<f64>().sqrt() - 512.0).abs() < 1.0);
    assert!(s.players[0].arms.shot_ready(s.clock), "again at once");
    run(&mut w, &mut s, 80, None, 0.0);
    // A shotgun in hand is a shotgun; 1 is the mouth again.
    s.players[0].arms.give_weapon(1, false);
    let ammo = s.players[0].arms.ammo;
    assert!(s.click());
    run(&mut w, &mut s, 1, None, 0.0);
    assert_eq!((shots(&s), s.players[0].arms.ammo), (1, ammo - 1));
    s.players[0].arms.select_slot(1);
    run(&mut w, &mut s, 120, None, 0.0);
    assert!(s.players[0].arms.uses_mouth() && s.click());
    run(&mut w, &mut s, 1, None, 0.0);
    assert_eq!((shots(&s), s.players[0].arms.ammo), (2, ammo - 1));
    // It has no pistol to keep when it is somebody else.
    say(&mut w, "Marine");
    run(&mut w, &mut s, 40, None, 0.0);
    assert_eq!(s.players[0].arms.active, None);
    assert!(!s.click());
}

/// Six clicks of the pistol, and of the mouth, kill who has 100 health.
#[test]
fn six_shots_kill_a_monster() {
    for who in ["Marine", "Flyer"] {
        let doc = format!(
            r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}}],"things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"id":"start","name":"Start","primary":true,"angle":0,"character":"{who}"}}}},{{"type":"monster","pos":[-300,64,0],"properties":{{"id":"m","name":"M","monster_type":"human","health":100,"speed_scale":0.0,"non_hostile":true}}}}]}}"#
        );
        let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
        let mut s = PlaySession::start(&mut w).unwrap();
        run(&mut w, &mut s, 2, None, 0.0);
        if who == "Marine" {
            s.players[0].arms.give_weapon(0, true);
            run(&mut w, &mut s, 60, None, 0.0);
        }
        let row = w.things.row(w.things.handle(1)).unwrap();
        let mut left = Vec::new();
        for _ in 0..6 {
            assert!(s.click(), "{who}");
            run(&mut w, &mut s, 60, None, 0.0);
            left.push(
                w.things.props[row]
                    .get("health")
                    .and_then(Value::as_i64)
                    .unwrap(),
            );
        }
        assert_eq!(left[..5], [83, 66, 49, 32, 15], "{who}");
        assert!(
            w.things.props[row].get("dead").is_some_and(Value::truthy),
            "{who}"
        );
    }
}

/// Whoever is no flyer walks as before.
#[test]
fn the_others_walk() {
    let mut at = Vec::new();
    for who in ["", "Brute", "Marine, Hood, #c62828", "Nobody"] {
        let (mut w, mut s) = play(who);
        run(&mut w, &mut s, 20, Some(Action::Jump), 0.0);
        run(&mut w, &mut s, 60, None, 1.0);
        at.push(s.players[0].body.pos.to_array());
    }
    assert!(at.iter().all(|p| *p == at[0]), "{at:?}");
}

/// Where the map says to be as in Settings, a flyer chosen there flies;
/// elsewhere it is only seen as one, and walks.
#[test]
fn a_flyer_of_settings_flies_where_the_map_says_player() {
    for (who, flies) in [("Player", true), ("", false), ("Marine", false)] {
        let (mut w, mut s) = play(who);
        s.flyer_in_settings = [true, false];
        run(&mut w, &mut s, 2, None, 0.0);
        assert_eq!(s.players[0].body.flies, flies, "{who}");
        assert_eq!(s.players[0].arms.uses_mouth(), flies, "{who}");
    }
}

/// Whom a flyer bites bleeds, a monster and a player, whether the biter is
/// one or the other: on the floor or a wall, and in the air for a moment; not
/// with gore off. It sounds like paper being torn (owner).
#[test]
fn a_bite_draws_blood() {
    for (who, kind, gore) in [
        ("Flyer", "human", 1),
        ("Marine", "flying", 1),
        ("Flyer", "human", 0),
    ] {
        let doc = format!(
            r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}}],"things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"id":"start","name":"Start","primary":true,"angle":0,"character":"{who}"}}}},{{"type":"monster","pos":[-70,48,0],"properties":{{"id":"m","name":"M","monster_type":"{kind}","health":900}}}}]}}"#
        );
        let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
        let mut s = PlaySession::start(&mut w).unwrap();
        s.gunfire.set_gore_level(gore);
        let (mut torn, mut flew) = (false, 0);
        for _ in 0..240 {
            run(&mut w, &mut s, 1, None, 0.0);
            torn |= s
                .gameplay
                .state
                .sounds
                .iter()
                .any(|p| format!("{p:?}").contains("bite.wav"));
            flew = flew.max(s.gunfire.spurts.len());
        }
        assert!(torn, "{who}");
        assert_eq!(
            (!s.gunfire.blood.is_empty(), flew > 0),
            (gore > 0, gore > 0),
            "{who} {gore}"
        );
        assert!(flew < 8 && s.gunfire.blood.len() <= fio_sim::combat::MAX_BLOOD_DECALS);
        assert!(s.monsters.combat.hurt.is_empty());
    }
}

/// Whoever is shot bleeds, whoever shot them: a player by a monster, a monster
/// by a monster, as a monster by a player. Not with gore off; and nothing flies
/// through the air as of a bite.
#[test]
fn a_shot_draws_blood_whoever_fires() {
    for (foe, gore) in [("player", 1), ("monster", 1), ("monster", 0)] {
        let monster = |name: &str, x: f64, more: &str| {
            format!(
                r#"{{"type":"monster","pos":[{x},48,0],"properties":{{"id":"{name}","name":"{name}","monster_type":"human","health":900{more}}}}}"#
            )
        };
        let mut things = vec![monster("A", -300.0, r#","team":"A","awake":true"#)];
        if foe == "monster" {
            things.push(monster("B", -600.0, r#","team":"B","awake":true"#));
        }
        // (With two of them the player is out of sight, on the other side of a wall.)
        let wall = match foe {
            "player" => "",
            _ => r#",{"pos":[-100,256,0],"size":[16,512,8192],"id":"wall"}"#,
        };
        let doc = format!(
            r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}}{wall}],"things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"id":"start","name":"Start","primary":true,"angle":180,"character":"Marine"}}}},{}]}}"#,
            things.join(",")
        );
        let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
        let mut s = PlaySession::start(&mut w).unwrap();
        s.gunfire.set_gore_level(gore);
        let mut flew = 0;
        for _ in 0..600 {
            run(&mut w, &mut s, 1, None, 0.0);
            flew = flew.max(s.gunfire.spurts.len());
        }
        let hurt = match foe {
            "player" => s.players[0].vitals.health < 100.0,
            _ => (1..=2).any(|n| {
                let row = w.things.row(w.things.handle(n)).unwrap();
                let left = w.things.props[row].get("health").and_then(Value::as_i64);
                left < Some(900)
            }),
        };
        assert!(hurt, "{foe}");
        assert_eq!(!s.gunfire.blood.is_empty(), gore > 0, "{foe} {gore}");
        assert_eq!(flew, 0, "{foe}");
    }
}

/// Its mouth bites whom it touches, 15 once a second: by itself,
/// again and again, whatever it holds. Nobody else does.
#[test]
fn a_flyer_bites_whom_it_touches() {
    for (who, far, health, balls) in [
        ("Flyer", 70, 85, 0),
        ("Flyer, #c62828", 400, 100, 1),
        ("Marine", 70, 100, 0),
    ] {
        let flyer = who.starts_with("Flyer");
        let props = format!(
            r#"{{"type":"monster","pos":[-{far},48,0],"properties":{{"id":"m","name":"M","monster_type":"human","health":100}}}}"#
        );
        let doc = format!(
            r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}}],"things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"id":"start","name":"Start","primary":true,"angle":0,"character":"{who}"}}}},{props}]}}"#
        );
        let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
        let mut s = PlaySession::start(&mut w).unwrap();
        run(&mut w, &mut s, 2, None, 0.0);
        let m = w.things.handle(1);
        if far > 100 {
            assert!(s.click());
            run(&mut w, &mut s, 1, None, 0.0);
        }
        let left = w.things.props[w.things.row(m).unwrap()]
            .get("health")
            .and_then(Value::as_i64);
        let shot = s.monsters.combat.projectiles.len();
        assert_eq!((left, shot), (Some(health), balls), "{who}, {far} away");
        // With something in its hands, too: this one dies of the next six.
        if flyer && far < 100 {
            s.players[0].arms.weapons[1] = true;
            s.players[0].arms.select_slot(2);
            run(&mut w, &mut s, 380, None, 0.0);
            assert!(!s.players[0].arms.uses_mouth());
            let row = w.things.row(m).unwrap();
            assert!(w.things.props[row].get("dead").is_some_and(Value::truthy));
        }
    }
}

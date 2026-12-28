//! Monsters that take health and ammo pickups and count their shots, and
//! pickups that come back where they were placed (Rust only; PARITY.md,
//! "Monsters and pickups").

use fio_json::Value;
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::{Handle, World};

fn monster(at: [i32; 2], more: &str) -> String {
    format!(
        r#"{{"type":"monster","pos":[{},96,{}],"properties":{{"type":"monster","id":"m","name":"M","health":100,"damage":1,"sprite_width":128,"sprite_height":192,"wake_on_sight":false{more}}}}}"#,
        at[0], at[1]
    )
}

fn pickup(name: &str, at: [i32; 2], more: &str) -> String {
    format!(
        r#"{{"type":"prop_physics","pos":[{},16,{}],"properties":{{"id":"{name}","name":"{name}","render_mode":"billboard","physics_enabled":false,"collect_enabled":true,"collect_activation":"walk_over",{more}}}}}"#,
        at[0], at[1]
    )
}

const HEALTH: &str = r#""collect_type":"health","collect_value":30"#;
const AMMO: &str = r#""collect_type":"ammo","collect_value":6"#;
/// Nobody it hunts.
const CALM: &str = r#","non_hostile":true"#;

fn play(things: &[String]) -> (World, PlaySession) {
    play_with(things, "")
}
fn play_with(things: &[String], brushes: &str) -> (World, PlaySession) {
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}}{brushes}],"things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"name":"Start","primary":true,"angle":90}}}},{}]}}"#,
        things.join(",")
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let s = PlaySession::start(&mut w).unwrap();
    (w, s)
}

fn run(s: &mut PlaySession, w: &mut World, seconds: f64) {
    for _ in 0..(seconds / fio_sim::session::TICK_DT) as usize {
        s.step(w, &TickInput::default());
        s.step_monster_ai(w); // (every other tick, as the game's)
    }
}

fn at(w: &World, name: &str) -> Handle {
    let t = &w.things;
    let row = (0..t.len()).find(|&r| t.props[r].get("name").and_then(Value::as_str) == Some(name));
    t.handle(row.expect(name))
}
fn get(w: &World, name: &str, key: &str) -> Option<Value> {
    w.things.props[w.things.row(at(w, name)).unwrap()]
        .get(key)
        .cloned()
}
fn whole(w: &World, name: &str, key: &str) -> i64 {
    fio_ai::props::py_int(&get(w, name, key).unwrap()).unwrap()
}
fn collected(w: &World, name: &str) -> bool {
    get(w, name, "collect_collected") == Some(Value::Bool(true))
}
fn hurt(s: &mut PlaySession, w: &mut World, to: i64) {
    s.fire_input(w, "M", "SetHealth", &to.to_string());
    assert_eq!(whole(w, "M", "health"), to);
}

/// Hurt, it takes the health under it, no more than it began with, and only
/// if it is set to; the pickup returns by itself for the next.
#[test]
fn it_takes_the_health_it_stands_on() {
    for (takes, by, want) in [
        (true, "", 90),
        (false, "", 60),
        (true, r#","collect_by":"players""#, 60),
        (true, r#","collect_by":"monsters""#, 90),
    ] {
        let more = format!(
            "{CALM}{}",
            if takes { r#","takes_health":true"# } else { "" }
        );
        let kit = format!(r#"{HEALTH}{by},"collect_respawns":true,"collect_respawn_time":1.0"#);
        let (mut w, mut s) = play(&[monster([600, 0], &more), pickup("K", [620, 0], &kit)]);
        run(&mut s, &mut w, 0.2);
        assert!(!collected(&w, "K"), "whole, it leaves it");
        hurt(&mut s, &mut w, 60);
        run(&mut s, &mut w, 0.2);
        assert_eq!(whole(&w, "M", "health"), want, "{takes} {by}");
        assert_eq!(collected(&w, "K"), want == 90);
        run(&mut s, &mut w, 1.2);
        // Back, and topped up: 100, not 120.
        assert_eq!(whole(&w, "M", "health"), if want == 90 { 100 } else { 60 });
        s.stop(&mut w);
        assert_eq!(whole(&w, "M", "health"), 100);
    }
}

/// Low on health it goes to the nearest pickup in a clear line, round
/// nothing: one behind a wall is left; one against a wall it reaches for.
#[test]
fn it_goes_and_gets_it() {
    let more = format!(r#"{CALM},"takes_health":true,"seeks_pickups":true"#);
    let wall = r#",{"pos":[300,128,0],"size":[16,256,2048],"id":"wall"},{"pos":[1200,128,0],"size":[16,256,2048],"id":"far"}"#;
    let things = [
        monster([600, 0], &more),
        pickup("Behind", [280, 0], HEALTH),
        pickup("ByWall", [1180, 100], HEALTH),
    ];
    let (mut w, mut s) = play_with(&things, wall);
    hurt(&mut s, &mut w, 70);
    run(&mut s, &mut w, 2.0);
    assert!(
        !collected(&w, "ByWall"),
        "hurt a little, it does not go looking"
    );
    hurt(&mut s, &mut w, 40);
    run(&mut s, &mut w, 9.0);
    assert!(collected(&w, "ByWall"));
    assert!(!collected(&w, "Behind"));
    assert_eq!(whole(&w, "M", "health"), 70);
}

/// Each shot is one fewer; none left, it stops shooting and gives ground;
/// ammo is fetched, and it fights on. Stop gives it its shots back.
#[test]
fn it_counts_its_shots() {
    let more = r#","limited_ammo":true,"ammo":2"#;
    let (mut w, mut s) = play(&[monster([400, 0], more)]);
    run(&mut s, &mut w, 5.0);
    assert_eq!(whole(&w, "M", "ammo"), 0);
    assert_eq!(s.player_health(), 98.0, "two shots, no more");
    let x = w.things.pos[w.things.row(at(&w, "M")).unwrap()].x;
    run(&mut s, &mut w, 2.0);
    assert!(
        w.things.pos[w.things.row(at(&w, "M")).unwrap()].x > x + 100.0,
        "backs away"
    );
    s.stop(&mut w);
    assert_eq!(whole(&w, "M", "ammo"), 2);

    let more = r#","limited_ammo":true,"ammo":2,"takes_ammo":true,"seeks_pickups":true"#;
    let (mut w, mut s) = play(&[monster([400, 0], more), pickup("A", [500, 200], AMMO)]);
    run(&mut s, &mut w, 9.0);
    assert!(collected(&w, "A"));
    assert!(s.player_health() < 98.0, "{}", s.player_health());

    // And one that does not count them never stops.
    let (mut w, mut s) = play(&[monster([400, 0], "")]);
    run(&mut s, &mut w, 9.0);
    assert!(s.player_health() < 97.0);
    assert_eq!(get(&w, "M", "ammo"), None);
}

/// GiveAmmo and GiveHealth stop at what it began with; Respawn gives both
/// back; the outputs say how it stands, a pickup's with the monster behind it.
#[test]
fn the_wiring_gives_and_tells() {
    let more = format!(r#"{CALM},"limited_ammo":true,"ammo":8,"takes_health":true"#);
    let (mut w, mut s) = play(&[monster([600, 0], &more), pickup("K", [620, 0], HEALTH)]);
    s.fire_input(&mut w, "M", "GiveAmmo", "5");
    assert_eq!(whole(&w, "M", "ammo"), 8);
    hurt(&mut s, &mut w, 95);
    s.fire_input(&mut w, "M", "GiveHealth", "50");
    assert_eq!(whole(&w, "M", "health"), 100);
    hurt(&mut s, &mut w, 150);
    s.fire_input(&mut w, "M", "GiveHealth", "5");
    assert_eq!(
        whole(&w, "M", "health"),
        150,
        "one set above it keeps what it has"
    );
    hurt(&mut s, &mut w, 50);
    s.gameplay.state.outputs = Some(Vec::new());
    run(&mut s, &mut w, 0.1);
    let said = s.gameplay.state.outputs.take().unwrap();
    assert!(
        said.contains(&("K".into(), "OnCollected".into(), None)),
        "{said:?}"
    );
    assert!(
        said.contains(&("M".into(), "OnPickup".into(), Some("80".into()))),
        "{said:?}"
    );
}

/// The spent shots are the save's, and what it began with is still the map's.
#[test]
fn a_save_keeps_its_shots() {
    let more = r#","limited_ammo":true,"ammo":8,"takes_ammo":true"#;
    let (mut w, mut s) = play(&[monster([400, 0], more), pickup("A", [2000, 0], AMMO)]);
    run(&mut s, &mut w, 5.0);
    let left = whole(&w, "M", "ammo");
    assert!(left < 8 && left > 0, "{left}");
    let save = s.capture_save(&w, "m.json", "2026-01-01T00:00:00");
    s.stop(&mut w);
    assert_eq!(whole(&w, "M", "ammo"), 8);
    let mut s = PlaySession::start(&mut w).unwrap();
    let plan = fio_format::savegame::plan(save, None, "m.json", false).expect("accepted");
    s.restore_save(&mut w, plan);
    assert_eq!(whole(&w, "M", "ammo"), left);
    s.fire_input(&mut w, "M", "GiveAmmo", "99");
    assert_eq!(whole(&w, "M", "ammo"), 8);
}

/// A flying monster with nothing left to spit closes in and bites.
#[test]
fn an_empty_flyer_bites() {
    let more = r#","monster_type":"flying","limited_ammo":true,"ammo":0"#;
    let (mut w, mut s) = play(&[monster([400, 0], more)]);
    run(&mut s, &mut w, 8.0);
    assert!(s.player_health() < 100.0);
    assert_eq!(whole(&w, "M", "ammo"), 0);
}

/// One that can still shoot bites as well, from where it holds: Python's never
/// came near enough (owner). It bites monsters too.
#[test]
fn a_flyer_bites_whom_it_touches() {
    let more = r#","monster_type":"flying","damage":10"#;
    let (mut w, mut s) = play(&[monster([400, 0], more)]);
    run(&mut s, &mut w, 12.0);
    let left = s.player_health();
    // (Balls of 10 first, then a bite a second; none is asked of anybody.)
    assert!(left < 60.0, "{left}");
    let shots = s.monsters.combat.projectiles.len();
    assert_eq!(shots, 0, "it does not spit at whom it touches");
}

/// One that keeps off stays there and spits, gives way to whoever comes, and
/// bites when it cannot.
#[test]
fn a_flyer_that_keeps_off_spits() {
    let more = r#","monster_type":"flying","damage":1,"keeps_off":250,"shoots_every":0.2,"speed_scale":3.0"#;
    for from in [700, 90] {
        let (mut w, mut s) = play(&[monster([from, 0], more)]);
        run(&mut s, &mut w, 6.0);
        let t = &w.things;
        let at = t.pos[t.row(at(&w, "M")).unwrap()];
        let far = at.x.hypot(at.z);
        assert!((180.0..=255.0).contains(&far), "from {from}: {far}");
        assert!(
            !s.monsters.combat.projectiles.is_empty(),
            "from {from}: it spits"
        );
    }
    // Its back to a wall, nothing is left to it but to bite.
    let wall = r#",{"pos":[210,128,0],"size":[32,256,2048],"id":"wall"}"#;
    let (mut w, mut s) = play_with(&[monster([85, 0], more)], wall);
    run(&mut s, &mut w, 5.0);
    assert!(s.player_health() <= 70.0, "{}", s.player_health());
}

/// Two of them that meet part again, and spit at one another.
#[test]
fn flyers_that_keep_off_part() {
    let more = |name, team| {
        format!(
            r#","id":"{name}","name":"{name}","team":"{team}","monster_type":"flying","damage":1,"health":5000,"keeps_off":250,"shoots_every":0.2,"uses_weapons":true,"inventory_enabled":true"#
        )
    };
    let two = [
        monster([1500, 0], &more("A", "red")),
        monster([1580, 0], &more("B", "blue")),
    ];
    let (mut w, mut s) = play(&two);
    s.fire_input(&mut w, "A", "Aggro", "B");
    s.fire_input(&mut w, "B", "Aggro", "A");
    for keeps in ["0", "250"] {
        for name in ["A", "B"] {
            let who = at(&w, name);
            w.set_thing_property(who, "keeps_off", Value::from(keeps));
        }
        run(&mut s, &mut w, 6.0);
    }
    let t = &w.things;
    let [a, b] = ["A", "B"].map(|n| t.pos[t.row(at(&w, n)).unwrap()]);
    let far = (a - b).length();
    assert!((180.0..=260.0).contains(&far), "{far}");
}

/// Its ball is slow: one that aims ahead hits who runs across, one that does
/// not misses.
#[test]
fn a_flyer_that_aims_ahead_hits_who_runs() {
    let hits = |leads: u32| {
        let a = format!(
            r#","id":"A","name":"A","team":"red","monster_type":"flying","damage":10,"speed_scale":0.0,"shoots_every":0.3,"uses_weapons":true,"inventory_enabled":true,"leads":{leads}"#
        );
        let b = r#","id":"B","name":"B","team":"blue","health":9000,"speed_scale":0.0,"non_hostile":true"#;
        let (mut w, mut s) = play(&[monster([1500, 0], &a), monster([1900, -900], b)]);
        s.fire_input(&mut w, "A", "Aggro", "B");
        for _ in 0..360 {
            let b = at(&w, "B");
            let mut to = w.things.pos[w.things.row(b).unwrap()];
            to.z += 5.0;
            w.set_thing_pos(b, to);
            run(&mut s, &mut w, fio_sim::session::TICK_DT);
        }
        // (7 a ball.)
        (9000 - whole(&w, "B", "health")) / 7
    };
    let (plain, ahead) = (hits(0), hits(100));
    assert!(plain <= 1 && ahead >= 6, "{plain} {ahead}");
}

/// Spit that hits a wall leaves a large splat flat on it, whatever the gore
/// level, and they are gone after their time (owner).
#[test]
fn spit_splats_on_what_it_hits() {
    let a = r#","id":"A","name":"A","team":"red","monster_type":"flying","damage":10,"speed_scale":0.0,"shoots_every":0.3"#;
    let b =
        r#","id":"B","name":"B","team":"blue","health":9000,"speed_scale":0.0,"non_hostile":true"#;
    let wall = r#",{"pos":[2200,500,0],"size":[64,1000,8000],"id":"wall"}"#;
    let who = [monster([1500, 0], a), monster([1900, -900], b)];
    let (mut w, mut s) = play_with(&who, wall);
    s.gunfire.set_gore_level(0);
    s.fire_input(&mut w, "A", "Aggro", "B");
    for _ in 0..360 {
        let b = at(&w, "B");
        let mut to = w.things.pos[w.things.row(b).unwrap()];
        to.z += 5.0;
        w.set_thing_pos(b, to);
        run(&mut s, &mut w, fio_sim::session::TICK_DT);
    }
    let on_wall = |m: &&fio_sim::combat::BloodDecal| {
        m.forward == [1.0, 0.0, 0.0] && (m.centre[0] - 2168.0).abs() < 0.5 && m.width >= 100.0
    };
    let spit = &s.gunfire.spit;
    assert!(spit.iter().filter(on_wall).count() >= 3, "{spit:?}");
    assert!(spit.len() <= fio_sim::combat::MAX_SPIT_DECALS);
    assert!(s.gunfire.blood.is_empty());
}

/// Spit lies flat on what is seen there: a slope, a curve, a model, a loose
/// Prop, and not on the box round it (owner).
#[test]
fn spit_splats_on_every_surface() {
    let a = r#","id":"A","name":"A","team":"red","monster_type":"flying","damage":10,"speed_scale":0.0,"shoots_every":0.3"#;
    let b =
        r#","id":"B","name":"B","team":"blue","health":9000,"speed_scale":0.0,"non_hostile":true"#;
    let plane = |n: &str, d: f64| format!(r#"{{"n":[{n}],"d":{d},"texture":"default.png"}}"#);
    // A wall that leans back: its foot is 400 nearer than its top.
    let slope = [
        plane("0.9284766908852594,-0.3713906763541037,0", 185.7),
        plane("-0.9284766908852594,0.3713906763541037,0", 185.7),
        plane("0,1,0", 500.0),
        plane("0,-1,0", 500.0),
        plane("0,0,1", 4000.0),
        plane("0,0,-1", 4000.0),
    ]
    .join(",");
    let slope = format!(
        r#",{{"pos":[2400,500,0],"size":[800,1000,8000],"id":"slope","geometry":{{"planes":[{slope}]}}}}"#
    );
    // A tunnel's wall, bulging toward them.
    let points: Vec<String> = [-4000, 0, 4000]
        .iter()
        .flat_map(|z| [[200, -500], [-400, 0], [200, 500]].map(|[x, y]| format!("[{x},{y},{z}]")))
        .collect();
    let curve = format!(
        r#",{{"pos":[2300,500,0],"size":[400,1000,8000],"id":"curve","patch":{{"width":3,"height":3,"solid":true,"subdivisions":[8,4],"points":[{}]}},"geometry":{{"planes":[]}}}}"#,
        points.join(",")
    );
    let prop = |kind: &str, more: &str| {
        format!(
            r#"{{"type":"{kind}","pos":[2300,0,-300],"properties":{{"id":"P","name":"P","model_path":"assets/models/Oil_Drum.obj","scale":9,"collision_shape":"simple","mass":9000{more}}}}}"#
        )
    };
    for (what, brush, thing) in [
        ("a slope", slope.as_str(), None),
        ("a curve", curve.as_str(), None),
        ("a model", "", Some(prop("prop", ""))),
        (
            "a loose Prop",
            "",
            Some(prop(
                "prop_physics",
                r#","physics_enabled":true,"no_collision":false"#,
            )),
        ),
    ] {
        let mut who = vec![monster([1500, 0], a), monster([1900, -900], b)];
        who.extend(thing);
        let (mut w, mut s) = play_with(&who, brush);
        s.fire_input(&mut w, "A", "Aggro", "B");
        for _ in 0..360 {
            let b = at(&w, "B");
            let mut to = w.things.pos[w.things.row(b).unwrap()];
            to.z += 5.0;
            w.set_thing_pos(b, to);
            run(&mut s, &mut w, fio_sim::session::TICK_DT);
        }
        let there: Vec<_> = s
            .gunfire
            .spit
            .iter()
            .filter(|m| m.centre[0] > 1950.0)
            .collect();
        assert!(!there.is_empty(), "{what}: {:?}", s.gunfire.spit);
        for m in there {
            let [x, y, z] = m.forward;
            // Flat on it, and on the side it came from.
            assert!(
                ((x * x + y * y + z * z) - 1.0).abs() < 1e-4,
                "{what}: {m:?}"
            );
            assert!(
                x * (m.centre[0] - 1500.0) + z * m.centre[2] > 0.0,
                "{what}: {m:?}"
            );
            if what == "a slope" {
                // On the slope itself.
                let off = (m.centre[0] - 2400.0) * 0.928_476_690_885_259_4
                    - (m.centre[1] - 500.0) * 0.371_390_676_354_103_7;
                assert!((off + 185.7).abs() < 0.5, "{what}: {m:?}");
            }
        }
    }
}

/// Every flying monster bites as a player who flies, whatever its Damage: 15,
/// one a second.
#[test]
fn any_flyer_bites_once_a_second() {
    bites(r#","monster_type":"flying""#, 59..=62);
    bites(r#","monster_type":"flying","damage":60"#, 59..=62);
}

/// One that takes up weapons, as the bots do, bites besides, as a player does:
/// its mouth is its pistol, and it goes on spitting (owner).
#[test]
fn a_bite_keeps_nobody_from_spitting() {
    let more = r#","monster_type":"flying","damage":25,"uses_weapons":true,"inventory_enabled":true,"shoots_every":0.5"#;
    let spat = bites(more, 59..=62);
    assert!(spat >= 2, "{spat}");
    // Haste: all attacks twice as fast.
    let spat = bites(&format!(r#"{more},"fire_scale":2.0"#), 29..=32);
    assert!(spat >= 2, "{spat}");
}

/// It bites so many ticks apart; how often it hit with a ball too.
fn bites(more: &str, ticks: std::ops::RangeInclusive<i32>) -> usize {
    let (mut w, mut s) = play(&[monster([70, 0], more)]);
    let (mut bites, mut spits) = (Vec::new(), 0);
    let mut health = s.player_health();
    for tick in 0..240 {
        run(&mut s, &mut w, fio_sim::session::TICK_DT);
        let lost = health - s.player_health();
        health = s.player_health();
        // (17 a ball.)
        if [15.0, 32.0].contains(&lost) {
            bites.push(tick);
        }
        if [17.0, 32.0].contains(&lost) {
            spits += 1;
        }
    }
    assert!(
        bites.len() >= 2 && ticks.contains(&(bites[1] - bites[0])),
        "{bites:?}"
    );
    spits
}

/// The sixth shot kills whoever has 100 health, of a pistol and of the mouth
/// of one that flies: 17 each.
#[test]
fn six_shots_of_the_pistol_kill() {
    let armed = r#","speed_scale":0.0,"damage":25,"uses_weapons":true,"shoots_every":0.5,"inventory_enabled":true"#;
    for more in [r#","inventory":{"gun1":1}"#, r#","monster_type":"flying""#] {
        let (mut w, mut s) = play(&[monster([400, 0], &format!("{armed}{more}"))]);
        let (mut hurts, mut health) = (Vec::new(), s.player_health());
        for _ in 0..900 {
            run(&mut s, &mut w, fio_sim::session::TICK_DT);
            let now = s.player_health();
            if now < health {
                hurts.push(health - now);
            }
            health = now;
            if health <= 0.0 {
                break;
            }
        }
        assert_eq!(hurts, [17.0, 17.0, 17.0, 17.0, 17.0, 15.0], "{more}");
    }
}

/// With a pace of its own it shoots about as fast as a person clicks: not
/// like a clock, and never faster than was said. Without, as ever.
#[test]
fn it_shoots_at_a_pace_of_its_own() {
    let shots = |pace: &str| {
        let more = format!(r#","uses_weapons":true{pace}"#);
        let (mut w, mut s) = play(&[monster([400, 0], &more)]);
        let (mut at, mut health) = (Vec::new(), s.player_health());
        for tick in 0..600 {
            run(&mut s, &mut w, fio_sim::session::TICK_DT);
            let now = s.player_health();
            if now < health {
                at.push(tick);
            }
            health = now;
        }
        at.windows(2).map(|w| w[1] - w[0]).collect::<Vec<i32>>()
    };
    let own = shots(r#","shoots_every":0.5"#);
    assert!((12..=19).contains(&own.len()), "{own:?}");
    assert!(own.iter().all(|gap| (29..=43).contains(gap)), "{own:?}");
    assert!(own.iter().min() != own.iter().max(), "{own:?}");
    let usual = shots("");
    assert!(usual.iter().all(|gap| (89..=93).contains(gap)), "{usual:?}");
}

/// Who took it is the activator of what the pickup's wires do: the console
/// names the monster.
#[test]
fn the_monster_is_the_activator() {
    let wires = r#""io_connections":[{"output":"OnCollected","target":"M","input":"Wake","parameter":"","delay":0.0,"fire_once":false}],"properties""#;
    let kit = pickup("K", [620, 0], HEALTH).replace(r#""properties""#, wires);
    let more = format!(r#"{CALM},"takes_health":true"#);
    let (mut w, mut s) = play(&[monster([600, 0], &more), kit]);
    hurt(&mut s, &mut w, 50);
    s.gameplay.io.explain = true;
    s.gameplay.io.debug_enabled = true;
    s.gameplay.state.log = Some(Vec::new());
    run(&mut s, &mut w, 0.2);
    assert!(collected(&w, "K"));
    let log = s.gameplay.state.log.take().unwrap();
    assert!(
        log.iter()
            .any(|(_, l)| l.contains("OnCollected") && l.ends_with(" by M")),
        "{log:?}"
    );
}

/// It says so once when its shots run low, and once when they are gone; one
/// that does not count them has no use for GiveAmmo.
#[test]
fn it_says_when_it_runs_low() {
    let (mut w, mut s) = play(&[monster([400, 0], r#","limited_ammo":true,"ammo":4"#)]);
    s.gameplay.state.outputs = Some(Vec::new());
    run(&mut s, &mut w, 9.0);
    assert_eq!(whole(&w, "M", "ammo"), 0);
    let said = s.gameplay.state.outputs.take().unwrap();
    let times = |what: &str| said.iter().filter(|o| o.0 == "M" && o.1 == what).count();
    assert_eq!(
        (times("OnAttack"), times("OnLowAmmo"), times("OnOutOfAmmo")),
        (4, 1, 1),
        "{said:?}"
    );

    let (mut w, mut s) = play(&[monster([400, 0], CALM)]);
    s.fire_input(&mut w, "M", "GiveAmmo", "5");
    assert_eq!(get(&w, "M", "ammo"), None);
}

/// One off to fetch something goes on from a save as it went: to the same
/// pickup, and looking for the next at the same moment.
#[test]
fn a_save_keeps_what_it_is_off_to_fetch() {
    let more = r#","takes_health":true,"seeks_pickups":true"#;
    let kit = |n: &str, at| {
        pickup(
            n,
            at,
            r#""collect_type":"health","collect_value":5,"collect_respawns":true,"collect_respawn_time":4.3"#,
        )
    };
    let things = [
        monster([600, 0], &format!("{CALM}{more}")),
        kit("A", [900, 200]),
        kit("B", [600, -500]),
    ];
    let goes = |s: &mut PlaySession, w: &mut World| {
        let mut tick = || {
            run(s, w, fio_sim::session::TICK_DT);
            let place = w.things.pos[w.things.row(at(w, "M")).unwrap()];
            (place, collected(w, "A"), collected(w, "B"))
        };
        (0..400).map(|_| tick()).collect::<Vec<_>>()
    };
    // On its way, and between two looks.
    for wait in [0.7, 4.0, 5.1, 6.2, 7.3, 8.4] {
        let (mut w, mut s) = play(&things);
        hurt(&mut s, &mut w, 20);
        run(&mut s, &mut w, wait);
        let save = s.capture_save(&w, "m.json", "2026-01-01T00:00:00");
        let on = goes(&mut s, &mut w);
        assert!(on.first() != on.last(), "it gets about after {wait} s");
        let plan = fio_format::savegame::plan(save, None, "m.json", false).expect("accepted");
        s.restore_save(&mut w, plan);
        let again = goes(&mut s, &mut w);
        let parts = on.iter().zip(&again).position(|(a, b)| a != b);
        assert_eq!(parts, None, "from tick {parts:?} after {wait} s");
    }
}

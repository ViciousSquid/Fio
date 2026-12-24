//! Monsters with nothing to do are not gone over (`fio_ai::rest`): what may
//! concern one still finds it, in the step it always did.

use fio_json::Value;
use fio_math::DVec3;
use fio_sim::session::PlaySession;
use fio_world::{Handle, World};

fn play(things: &str) -> (World, PlaySession) {
    let doc = format!(
        r#"{{"version":5,"brushes":[
            {{"id":"floor","pos":[0,-8,0],"size":[32768,16,32768]}},
            {{"id":"shelf","pos":[0,292,-3000],"size":[512,16,512]}}],
          "things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"id":"start","primary":true}}}},{things}]}}"#
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let s = PlaySession::start(&mut w).unwrap();
    (w, s)
}

fn named(w: &World, id: &str) -> Handle {
    let r = (0..w.things.len()).find(|&r| &*w.things.ids[r] == id);
    w.things.handle(r.unwrap())
}

fn has(w: &World, h: Handle, key: &str) -> bool {
    let r = w.things.row(h).unwrap();
    w.things.props[r].get(key).is_some_and(Value::truthy)
}

fn y(w: &World, h: Handle) -> f64 {
    w.things.pos[w.things.row(h).unwrap()].y
}

fn ticks(w: &mut World, s: &mut PlaySession, n: usize) {
    (0..n).for_each(|_| s.tick_on(w));
}

const SLEEPER: &str = r#"{"type":"monster","pos":[0,96,-3000],"properties":{"id":"m","wake_on_sight":true,"can_hear":true,"sprite_height":192TEAM}}"#;

/// Two ticks, an AI step among them, after a second of rest.
fn rested(team: &str) -> (World, PlaySession, Handle) {
    let (mut w, mut s) = play(&SLEEPER.replace("TEAM", team));
    let m = named(&w, "m");
    ticks(&mut w, &mut s, 60);
    let looked = s.monsters.ai.roll.rows_looked_at;
    ticks(&mut w, &mut s, 60);
    assert_eq!(s.monsters.ai.roll.rows_looked_at, looked, "it rests");
    assert!(!has(&w, m, "awake"));
    (w, s, m)
}

#[test]
fn a_player_who_comes_near_wakes_one() {
    let (mut w, mut s, m) = rested("");
    // (Its sight is 1024, from its middle to the player's.)
    s.players[0].body.pos.z = -3000.0 + 1030.0;
    ticks(&mut w, &mut s, 20);
    assert!(!has(&w, m, "awake"), "not yet");
    s.players[0].body.pos.z = -3000.0 + 1000.0;
    ticks(&mut w, &mut s, 2);
    assert!(has(&w, m, "awake"));
}

#[test]
fn an_enemy_who_comes_near_wakes_one() {
    let (mut w, mut s, m) = rested(r#","team":"red""#);
    let other = |team: &str| {
        let text = format!(
            r#"{{"type":"monster","pos":[0,96,-3500],"properties":{{"wake_on_sight":false,"triggered":true,"team":"{team}"}}}}"#
        );
        fio_json::parse(&text).unwrap()
    };
    let friend = w.add_thing_record(other("red").as_object().unwrap());
    ticks(&mut w, &mut s, 4);
    assert!(!has(&w, m, "awake"));
    // It stands there, and changes sides.
    w.set_thing_property(friend, "team", Value::Str("blue".into()));
    ticks(&mut w, &mut s, 2);
    assert!(has(&w, m, "awake"));
}

#[test]
fn a_noise_wakes_one_that_hears_it() {
    let (mut w, mut s, m) = rested("");
    let now = s.monsters.combat.noise.events.len();
    assert_eq!(now, 0);
    let clock = s.clock;
    let noise = &mut s.monsters.combat.noise;
    noise.emit([0.0, 96.0, 0.0], "gunfire", 1.0, clock);
    ticks(&mut w, &mut s, 6);
    assert!(!has(&w, m, "awake"), "too far off");
    let clock = s.clock;
    let noise = &mut s.monsters.combat.noise;
    noise.emit([0.0, 96.0, -2100.0], "gunfire", 1.0, clock);
    ticks(&mut w, &mut s, 2);
    assert!(has(&w, m, "awake"));
}

#[test]
fn one_moved_or_written_to_is_looked_at_again() {
    let (mut w, mut s, m) = rested("");
    w.set_thing_pos(m, DVec3::new(0.0, 96.0, -900.0));
    ticks(&mut w, &mut s, 2);
    assert!(has(&w, m, "awake"), "put down beside the player");
    let (mut w, mut s, m) = rested("");
    w.set_thing_property(m, "wake_on_sight", Value::Bool(false));
    ticks(&mut w, &mut s, 2);
    assert!(has(&w, m, "awake"), "one that does not wait for anybody");
}

#[test]
fn a_dead_one_falls_when_what_it_lies_on_goes() {
    let body =
        r#"{"type":"monster","pos":[0,420,-3000],"properties":{"id":"m","sprite_height":192}}"#;
    let (mut w, mut s) = play(body);
    let m = named(&w, "m");
    w.set_thing_property(m, "dead", Value::Bool(true));
    ticks(&mut w, &mut s, 120);
    assert_eq!(y(&w, m), 300.0 + 96.0, "on the shelf");
    let looked = s.monsters.ai.roll.rows_looked_at;
    ticks(&mut w, &mut s, 60);
    assert_eq!(s.monsters.ai.roll.rows_looked_at, looked, "it rests");
    let shelf = w.brushes.handle(1);
    w.set_brush_field(shelf, "hidden", Value::Bool(true));
    ticks(&mut w, &mut s, 120);
    assert_eq!(y(&w, m), 96.0, "on the floor");
    // It is up again.
    w.set_thing_property(m, "dead", Value::Bool(false));
    w.set_thing_property(m, "awake", Value::Bool(true));
    w.set_thing_pos(m, DVec3::new(0.0, 140.0, -3000.0));
    ticks(&mut w, &mut s, 60);
    assert_eq!(y(&w, m), 96.0);
}

/// A raft that follows its PathNodes goes where the grid has no mover filed:
/// whoever rests there is lifted by it, the dead and a bystander alike.
#[test]
fn a_mover_far_from_where_it_began_finds_those_at_rest() {
    let monster = |id: &str, z: i32, more: &str| {
        format!(
            r#"{{"type":"monster","pos":[3000,96,{z}],"properties":{{"id":"{id}","sprite_height":192{more}}}}}"#
        )
    };
    let stop = |id: &str, x: i32, next: &str| {
        format!(
            r#"{{"type":"pathnode","pos":[{x},20,0],"properties":{{"id":"{id}","name":"{id}","next_node":"{next}"}}}}"#
        )
    };
    let things = [
        r#"{"type":"playerstart","pos":[0,48,-9000],"properties":{"id":"start","primary":true}}"#
            .into(),
        monster("dead", -100, ""),
        monster("by", 100, r#","non_hostile":true,"wake_on_sight":false"#),
        stop("P", 0, "Q"),
        stop("Q", 6000, "P"),
    ];
    let doc = format!(
        r#"{{"version":5,"brushes":[
            {{"id":"floor","pos":[0,-8,0],"size":[32768,16,32768]}},
            {{"id":"raft","name":"raft","pos":[0,20,0],"size":[400,40,600],"is_mover":true,"start_on":true,"path_target":"P","speed":400}}],
          "things":[{}]}}"#,
        things.join(",")
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    let [dead, by] = ["dead", "by"].map(|id| named(&w, id));
    w.set_thing_property(dead, "dead", Value::Bool(true));
    let mut top = [0.0f64; 2];
    for _ in 0..900 {
        ticks(&mut w, &mut s, 1);
        top = [top[0].max(y(&w, dead)), top[1].max(y(&w, by))];
    }
    assert_eq!(top, [136.0; 2], "the raft's top is at 40");
}

/// One that walks into a volume, as the batch or on its own, is pulled by it,
/// and so is one that stood about and was shoved there.
#[test]
fn a_monster_that_walks_into_a_gravity_volume_is_pulled() {
    let monster = |id: &str, z: i32, more: &str| {
        format!(
            r#"{{"type":"monster","pos":[-900,96,{z}],"properties":{{"id":"{id}","sprite_height":192,"wake_on_sight":false,"damage":0{more}}}}}"#
        )
    };
    let calm = r#","non_hostile":true"#;
    let things = [
        r#"{"type":"playerstart","pos":[80,48,0],"properties":{"id":"start","primary":true}}"#
            .into(),
        monster("chases", 0, ""),
        monster("told", 400, &format!(r#"{calm},"walk_to":"900 0 400""#)),
        monster("shoved", -400, calm),
    ];
    let doc = format!(
        r#"{{"version":5,"brushes":[
            {{"id":"floor","pos":[0,-8,0],"size":[32768,16,32768]}},
            {{"id":"up","pos":[-120,1000,0],"size":[160,2000,2000],"is_gravity_volume":true,"gravity_enabled":true,"gravity_direction":"up"}}],
          "things":[{}]}}"#,
        things.join(",")
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    s.players[0].vitals.god_mode = true;
    let all = ["chases", "told", "shoved"].map(|id| named(&w, id));
    let mut top = [0.0f64; 3];
    for tick in 0..900 {
        if tick == 120 {
            w.set_thing_pos(all[2], DVec3::new(-120.0, 96.0, -400.0));
        }
        ticks(&mut w, &mut s, 1);
        top = std::array::from_fn(|i| top[i].max(y(&w, all[i])));
    }
    assert!(top.iter().all(|&y| y > 500.0), "{top:?}");
}

//! A map that looks different at every start of Play: dice (`LogicDice`) are
//! rolled, and the output for each number shows its own group of brushes and
//! hides the others.

use fio_dice::Seeding;
use fio_json::Value;
use fio_sim::PlaySession;
use fio_world::World;

/// Two sets of three styles; one roll picks a style of each.
const SETS: [&str; 2] = ["Bunting", "Festoon"];

fn wire(output: &str, target: &str, input: &str, parameter: &str) -> String {
    format!(
        r#"{{"output":"{output}","target":"{target}","input":"{input}","parameter":"{parameter}","delay":0.0,"fire_once":false}}"#
    )
}

/// The groups of both sets, a string and a lamp each, all hidden, and the
/// dice whose nine results are the nine pairs.
fn world(seed: &str) -> World {
    let mut brushes = r#"{"name":"floor","id":"floor","pos":[0,-8,0],"size":[1024,16,1024]}"#.to_string();
    let (mut lamps, mut groups) = (String::new(), Vec::new());
    let mut wires: Vec<String> = Vec::new();
    for set in SETS {
        for i in 1..=3 {
            let at = i * 100;
            brushes += &format!(
                r#",{{"name":"string","id":"s{set}{i}","pos":[{at},200,0],"size":[100,40,1],"no_collision":true,"hidden":true}}"#,
            );
            lamps += &format!(
                r#",{{"type":"light","pos":[{at},190,0],"properties":{{"type":"light","name":"lamp","id":"l{set}{i}","hidden":true}}}}"#,
            );
            groups.push(format!(r#"{{"id":"g{set}{i}","name":"{set} {i}","visible":true,"ids":["s{set}{i}","l{set}{i}"]}}"#));
            wires.push(wire("OnRoll", &format!("{set} {i}"), "Hide", ""));
        }
    }
    for n in 0..9 {
        for (set, i) in SETS.iter().zip([n / 3, n % 3]) {
            wires.push(wire(&format!("OnRoll_{}", n + 1), &format!("{set} {}", i + 1), "Show", ""));
        }
    }
    let text = format!(
        r#"{{"version":5,"brushes":[{brushes}],"visgroups":[{}],"things":[
          {{"type":"playerstart","pos":[0,40,0],"properties":{{"type":"playerstart","name":"start","id":"start","primary":true,"angle":0,"random_seed":"{seed}"}},"io_connections":[{}]}},
          {{"type":"logic_dice","pos":[0,0,0],"properties":{{"type":"logic_dice","name":"Pick","id":"pick","dice":"1d9"}},"io_connections":[{}]}}{lamps}]}}"#,
        groups.join(","),
        wire("OnPlayerSpawn", "Pick", "Roll", ""),
        wires.join(","),
    );
    World::from_level(&fio_json::parse(&text).unwrap()).unwrap()
}

/// The groups of `styles` that are to be seen, each of them wholly or not at all.
fn shown(w: &World, groups: &[Vec<String>]) -> Vec<usize> {
    let seen = |id: &String| !w.is_hidden(w.lookup_id(id).unwrap_or_else(|| panic!("no {id}")));
    let mut met = Vec::new();
    for (i, ids) in groups.iter().enumerate() {
        let n = ids.iter().filter(|id| seen(id)).count();
        assert!(n == 0 || n == ids.len(), "{n} of group {i}'s {}", ids.len());
        if n > 0 {
            met.push(i);
        }
    }
    met
}

/// Each start of Play shows one style of each set whole and nothing of the
/// others, and every pair comes; Stop hides them all again.
/// `FIO_ATRIUM_MAP`: the same of a map on disk that has the groups.
#[test]
fn every_start_shows_a_style_of_each_set_and_all_pairs_come() {
    let (mut w, starts) = match std::env::var("FIO_ATRIUM_MAP") {
        Ok(path) => (World::from_level(&fio_json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()).unwrap(), 45),
        Err(_) => (world(""), 150),
    };
    let sets = SETS.map(|set| {
        let all = w.level_value("visgroups").and_then(Value::as_array).unwrap();
        [1, 2, 3].map(|i| -> Vec<String> {
            let name = format!("{set} {i}");
            let g = all.iter().find(|g| g.get("name").and_then(Value::as_str) == Some(&name)).unwrap();
            let ids = g.get("ids").and_then(Value::as_array).unwrap();
            ids.iter().map(|i| i.as_str().unwrap().to_string()).collect()
        })
    });
    let none = |w: &World| sets.iter().all(|s| shown(w, s).is_empty());
    assert!(none(&w));
    w.seeding = Seeding::Fresh;
    let mut times = [0; 9];
    for _ in 0..starts {
        let mut s = PlaySession::start(&mut w).unwrap();
        // What the start's outputs wrote is in the world from the first tick.
        s.tick_on(&mut w);
        let met = sets.each_ref().map(|set| shown(&w, set));
        assert!(met.iter().all(|m| m.len() == 1), "{met:?}");
        times[met[0][0] * 3 + met[1][0]] += 1;
        s.stop(&mut w);
        assert!(none(&w));
    }
    println!("{times:?}");
    // (A map from disk takes longer to start: most of the pairs will do.)
    let came = times.iter().filter(|n| **n > 0).count();
    assert!(came >= if starts == 150 { 9 } else { 6 }, "{times:?}");
}

/// The totals a map's dice come to in the first ticks of `plays` Plays.
fn totals(w: &mut World, plays: usize) -> Vec<(u64, i64)> {
    let mut found = Vec::new();
    for _ in 0..plays {
        let mut s = PlaySession::start(w).unwrap();
        s.tick_on(w);
        let last = s.gameplay.io.rolls.last().expect("a roll");
        found.push((s.seed, last.roll.total));
        s.stop(w);
    }
    found
}

/// Nobody chose a seed: 1234, each time. The map's own: that one, whatever
/// the program starts Plays with, unless the user fixed another.
#[test]
fn a_play_begins_at_its_seed() {
    let same = totals(&mut world(""), 5);
    assert!(same.iter().all(|p| *p == same[0] && p.0 == 1234), "{same:?}");
    let mut w = world("77");
    w.seeding = Seeding::Fresh;
    let of_map = totals(&mut w, 5);
    assert!(of_map.iter().all(|p| *p == of_map[0] && p.0 == 77), "{of_map:?}");
    w.seeding = Seeding::Fixed(1234);
    assert_eq!(totals(&mut w, 1)[0], same[0]);
    let mut w = world("");
    w.seeding = Seeding::Fresh;
    let fresh = totals(&mut w, 5);
    assert!(fresh.iter().any(|p| p.0 != fresh[0].0), "{fresh:?}");
}

/// A saved game goes on where its random numbers were: loaded twice, it rolls
/// the same twice.
#[test]
fn a_saved_game_rolls_on_as_it_would_have() {
    let mut w = world("");
    w.seeding = Seeding::Fresh;
    let mut s = PlaySession::start(&mut w).unwrap();
    s.tick_on(&mut w);
    let saved = Value::Object(s.capture_save(&w, "maps/x.json", ""));
    let rolls = |s: &mut PlaySession, w: &mut World| -> Vec<i64> {
        let one = |_| {
            s.fire_input(w, "Pick", "Roll", "");
            s.gameplay.io.rolls.last().unwrap().roll.total
        };
        (0..12).map(one).collect()
    };
    let played_on = rolls(&mut s, &mut w);
    let seed = s.seed;
    s.stop(&mut w);
    let mut s = PlaySession::start(&mut w).unwrap();
    for _ in 0..2 {
        let plan = fio_format::savegame::plan(saved.as_object().unwrap().clone(), None, "maps/x.json", true).unwrap();
        s.restore_save(&mut w, plan);
        assert_eq!(s.seed, seed);
        assert_eq!(rolls(&mut s, &mut w), played_on);
    }
}

/// A Prop shown as Play starts wakes bodies, so all of a Big World's are
/// brought back at once, those too far off to have been made too: each is
/// still found where it is filed.
#[test]
fn a_prop_shown_at_the_start_of_a_big_world_leaves_every_body_found() {
    let shape = r#""model_path":"m.obj","collision_size":[8,8,8],"physics_enabled":true,"mass":1"#;
    let crates: String = (0..6)
        .map(|k| format!(r#",{{"type":"prop_physics","pos":[{},4,0],"properties":{{"type":"prop_physics","name":"crate","id":"c{k}",{shape}}}}}"#, if k < 3 { 60 + k * 20 } else { 6000 + k * 20 }))
        .collect();
    let text = format!(
        r#"{{"version":5,"mass_unit":"kg","brushes":[{{"name":"floor","id":"floor","pos":[0,-8,0],"size":[1024,16,1024]}}],"things":[
          {{"type":"playerstart","pos":[0,40,0],"properties":{{"type":"playerstart","name":"start","id":"start","primary":true,"angle":0}},"io_connections":[{}]}},
          {{"type":"BigWorld","pos":[0,0,0],"properties":{{"type":"BigWorld","name":"Big","id":"big","activation_radius":1000,"deactivation_radius":1400}}}},
          {{"type":"prop_physics","pos":[6000,4,90],"properties":{{"type":"prop_physics","name":"tree","id":"tree","hidden":true,{shape}}}}}{}]}}"#,
        wire("OnPlayerSpawn", "tree", "Show", ""),
        crates,
    );
    let mut w = World::from_level(&fio_json::parse(&text).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    assert!(s.streaming.is_some());
    for _ in 0..10 {
        s.tick_on(&mut w);
    }
    for id in ["c0", "c1", "c2"] {
        let Some(fio_world::ObjectRef::Thing(h)) = w.lookup_id(id) else {
            panic!("no {id}");
        };
        let row = s.props.row_of(h).unwrap_or_else(|| panic!("no body for {id}"));
        assert_eq!(s.props.things[row], h);
    }
    s.stop(&mut w);
}

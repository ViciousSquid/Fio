//! A map that looks different at every start of Play: a LogicState picks a
//! number (`Random`), and each of the others that share its store shows its
//! own group of brushes when the number is its own and hides it when not.

use fio_json::Value;
use fio_sim::PlaySession;
use fio_world::World;

const STYLES: [&str; 3] = ["Bunting 1", "Bunting 2", "Bunting 3"];

fn wire(output: &str, target: &str, input: &str, parameter: &str) -> String {
    format!(
        r#"{{"output":"{output}","target":"{target}","input":"{input}","parameter":"{parameter}","delay":0.0,"fire_once":false}}"#
    )
}

fn state(name: &str, wires: &str) -> String {
    format!(
        r#",{{"type":"logic_state","pos":[0,0,0],"properties":{{"type":"logic_state","name":"{name}","id":"{name}","store_name":"bunting"}},"io_connections":[{wires}]}}"#
    )
}

/// Three groups of two strings each, all hidden, and what picks one of them.
fn world() -> World {
    let mut brushes = r#"{"name":"floor","id":"floor","pos":[0,-8,0],"size":[1024,16,1024]}"#.to_string();
    let (mut groups, mut things) = (Vec::new(), String::new());
    for (i, style) in STYLES.iter().enumerate() {
        for k in 0..2 {
            brushes += &format!(
                r#",{{"name":"string","id":"s{i}{k}","pos":[{},200,0],"size":[100,40,1],"no_collision":true,"hidden":true}}"#,
                i * 100 + k * 40
            );
        }
        groups.push(format!(r#"{{"id":"g{i}","name":"{style}","visible":true,"ids":["s{i}0","s{i}1"]}}"#));
        let shows = [wire("OnTrue", style, "Show", ""), wire("OnFalse", style, "Hide", "")].join(",");
        things += &state(&format!("Is_{i}"), &shows);
    }
    let asks: Vec<String> = (0..3).map(|i| wire("OnValueSet", &format!("Is_{i}"), "Compare", &format!("style=={}", i + 1))).collect();
    things += &state("Pick", &asks.join(","));
    let text = format!(
        r#"{{"version":5,"brushes":[{brushes}],"visgroups":[{}],"things":[
          {{"type":"playerstart","pos":[0,40,0],"properties":{{"type":"playerstart","name":"start","id":"start","primary":true,"angle":0}},"io_connections":[{}]}}{things}]}}"#,
        groups.join(","),
        wire("OnPlayerSpawn", "Pick", "Random", "style,1,3"),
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

/// Each start of Play shows one style whole and nothing of the others, and
/// every style comes; Stop hides them all again. `FIO_BUNTING_MAP`: the same
/// of a map on disk that has the groups.
#[test]
fn every_start_shows_one_style_and_all_of_them_come() {
    let (mut w, starts) = match std::env::var("FIO_BUNTING_MAP") {
        Ok(path) => (World::from_level(&fio_json::parse(&std::fs::read_to_string(path).unwrap()).unwrap()).unwrap(), 24),
        Err(_) => (world(), 60),
    };
    let groups: Vec<Vec<String>> = {
        let all = w.level_value("visgroups").and_then(Value::as_array).unwrap();
        let ids = |g: &Value| -> Vec<String> {
            let ids = g.get("ids").and_then(Value::as_array).unwrap();
            ids.iter().map(|i| i.as_str().unwrap().to_string()).collect()
        };
        STYLES.iter().map(|s| ids(all.iter().find(|g| g.get("name").and_then(Value::as_str) == Some(*s)).unwrap())).collect()
    };
    assert_eq!(shown(&w, &groups), []);
    let mut times = [0; 3];
    for _ in 0..starts {
        let mut s = PlaySession::start(&mut w).unwrap();
        // What the start's outputs wrote is in the world from the first tick.
        s.tick_on(&mut w);
        let met = shown(&w, &groups);
        assert_eq!(met.len(), 1, "{met:?}");
        times[met[0]] += 1;
        s.stop(&mut w);
        assert_eq!(shown(&w, &groups), []);
    }
    println!("{times:?}");
    assert!(times.iter().all(|n| *n > 0), "{times:?}");
}

//! What every input of every kind of object does, written down line by line in
//! `tests/diff/io_table.txt`: the outputs it fires and when, what it changes
//! of any object, where things move to, and what it asks of the console.
//!
//! After an intended change, `FIO_DIFF_BLESS=1 cargo test -p fio-diff --test
//! io_table` writes the file anew: read what changed in it, and commit it with
//! the change.

use std::collections::BTreeMap;
use std::fmt::Write;

use fio_diff::{load_world_doc, workspace_root};
use fio_json::Value;
use fio_sim::PlaySession;
use fio_world::{ObjectRef, World};

/// The object each kind is tried on, beyond its place and name `T`.
fn made_as(kind: &str) -> &'static str {
    match kind {
        "door" => {
            r#""is_door":true,"door_direction":"up","door_distance":64,"door_speed":300,"open_time":0.3"#
        }
        "mover" => {
            r#""is_mover":true,"direction":[1,0,0],"distance":40,"speed":200,"path_target":"N1""#
        }
        "trigger" => r#""is_trigger":true,"trigger_type":"Once""#,
        "gravity" => r#""is_gravity_volume":true"#,
        "brush" => {
            r#""gui_faces":{"north":{"pages":["Main","Second"],"page":"Main","elements":[
                {"type":"label","name":"Title","text":"Hi {param.p}","rect":[8,8,80,16]},
                {"type":"button","name":"Go","text":"Go","output":"OnGo","value":"v7","rect":[8,40,40,16]},
                {"type":"list","name":"Menu","items":["One","Two","Three"],"output":"OnPick","rect":[8,60,80,40]}]}}"#
        }
        "decal" => r#""texture":"assets/decals/Arrow.png","width":64,"height":64"#,
        "levelchanger" => r#""target_map":"NextMap","destination_spawn":"Lobby""#,
        "logic_camera" => r#""path_target":"N1","speed":900"#,
        "logic_command" => r#""command":"echo one""#,
        "logic_spawner" => r#""spawn_type":"light""#,
        "logic_state" => {
            r#""store_name":"store","initial_data":{"a":1,"word":"hello","f":1.5,"flag":true}"#
        }
        "logic_timer" => r#""interval":0.2"#,
        "monster" => r#""triggered":true,"wake_on_sight":false,"health":80"#,
        "portal" => r#""portal_target":"P2","active":true"#,
        "prop" => {
            r#""render_mode":"billboard","sprite_path":"assets/sprites/bluekey.png","collect_enabled":true"#
        }
        "speaker" => r#""sound_file":"sounds/activate.wav""#,
        _ => "",
    }
}

/// What an input is given: each of these, and nothing at all.
fn given(kind: &str, input: &str) -> &'static [&'static str] {
    match input.to_lowercase().as_str() {
        "add" | "subtract" | "multiply" | "divide" | "min" | "max" => &["a,3", "a,x"],
        "increment" | "decrement" => &["a", "fresh"],
        "clamp" => &["a,2,3"],
        "setvalue" if kind == "logic_state" => &["a=5", "b=word", "=5"],
        "setvalue" => &["7"],
        "getvalue" | "exists" | "missing" | "clearkey" | "toggle" if kind == "logic_state" => {
            &["a", "flag", "none"]
        }
        "compare" | "testvalue" => &["a==1", "a>3"],
        "copyfrom" => &["other"],
        "copyvalue" => &["a,z", "other.k,z"],
        "setobjectvalue" => &["seen=1"],
        "getobjectvalue" => &["seen"],
        "damage" => &["5", "200"],
        "sethealth" | "respawn" => &["55"],
        "setcolor" | "settint" => &["10 20 30", "red"],
        "settextcolor" => &["red", "#12abcd"],
        "setgravity" => &["up", "0 1 0.2", "sideways"],
        "settarget" => &["P3", "nobody"],
        "setpathtarget" | "movetopathnode" | "settargetnode" | "followpath" | "lookat" => {
            &["N2", "nowhere"]
        }
        "teleport" => &["N2"],
        "setspawntype" => &["Speaker", "nothing"],
        "settype" => &["orb", "nothing"],
        "setemitter" => &["steam", "soot"],
        "setloop" => &["on", "maybe"],
        "setcustomgif" => &["assets/gifs/x.gif"],
        "setfont" => &["nonesuch"],
        "settext" => &["Hello"],
        "setscreentext" => &["Boom in"],
        "setcommand" | "runcommand" => &["echo hi"],
        "changelevel" => &["Other"],
        "setguibackground" => &["Dev/512.jpg"],
        "setguipage" => &["Second", "Third"],
        "setguiparam" => &["p=5"],
        "setguitext" => &["Title,Hello"],
        "additem" | "addlistitem" => &["Menu,Four"],
        "clearlist" => &["Menu"],
        "setlistitems" => &["Menu,A|B"],
        "selectlistitem" => &["Menu,Two", "Menu,9"],
        "presselement" | "enableelement" | "disableelement" | "showelement" | "hideelement"
        | "toggleelement" => &["Go", "nope"],
        "trigger" | "toggleinput" | "clearinput" => &["b"],
        i if i.starts_with("set") => &["2", "junk"],
        "fadein" | "fadeout" | "shake" => &["0.1"],
        _ => &[],
    }
}

/// `ticks` of Play of T, a floor, and what an input may name.
fn world(kind: &str) -> World {
    let made = made_as(kind);
    let more = if made.is_empty() { "" } else { "," };
    let is_brush = matches!(kind, "brush" | "door" | "mover" | "trigger" | "gravity");
    let (brush, thing) = match is_brush {
        true => (
            format!(r#",{{"id":"t","name":"T","pos":[600,64,0],"size":[64,64,64]{more}{made}}}"#),
            String::new(),
        ),
        false => (
            String::new(),
            format!(
                r#",{{"type":"{kind}","pos":[600,64,0],"properties":{{"id":"t","name":"T"{more}{made}}}}}"#
            ),
        ),
    };
    let text = format!(
        r#"{{"version":5,"brushes":[{{"id":"floor","name":"Floor","pos":[0,-8,0],"size":[4096,16,4096]}}{brush}],
        "things":[
        {{"type":"playerstart","pos":[0,40,0],"properties":{{"id":"p","name":"P","primary":true}}}},
        {{"type":"path_node","pos":[600,64,300],"properties":{{"id":"n1","name":"N1","next_node":"N2"}}}},
        {{"type":"path_node","pos":[900,64,300],"properties":{{"id":"n2","name":"N2"}}}},
        {{"type":"portal","pos":[0,200,900],"properties":{{"id":"p2","name":"P2","portal_target":"T"}}}},
        {{"type":"portal","pos":[300,200,900],"properties":{{"id":"p3","name":"P3","portal_target":""}}}},
        {{"type":"logic_state","pos":[0,9,0],"properties":{{"id":"o","name":"O","store_name":"other","initial_data":{{"k":"v"}}}}}}
        {thing}]}}"#
    );
    load_world_doc(&fio_json::parse(&text).unwrap()).unwrap()
}

/// A play of `kind`: what was fired and asked for in it, and what every
/// object is at its end.
fn play(kind: &str, input: Option<(&str, &str)>) -> (Vec<String>, BTreeMap<String, String>) {
    const BEFORE: u64 = 3;
    const AFTER: u64 = 45;
    let mut w = world(kind);
    let mut s = PlaySession::start_in(&mut w, &workspace_root()).expect("a PlayerStart");
    s.gameplay.state.log = Some(Vec::new());
    for _ in 0..BEFORE {
        s.step(&mut w, &Default::default());
        s.step_monster_ai(&mut w);
    }
    s.gameplay.state.outputs = Some(Vec::new());
    s.take_sounds();
    if let Some((name, parameter)) = input {
        s.fire_input(&mut w, "T", name, parameter);
        let said = s.gameplay.state.log.clone().unwrap_or_default();
        let lost = |m: &&(String, String)| m.1.contains("not found!") || m.1.contains("No handler");
        assert_eq!(said.iter().find(lost), None, "{kind}.{name}");
    }
    let mut told = Vec::new();
    for t in 0..=AFTER {
        if t > 0 {
            s.step(&mut w, &Default::default());
            s.step_monster_ai(&mut w);
        }
        let g = &mut s.gameplay.state;
        for (who, output, value) in g.outputs.as_mut().unwrap().drain(..) {
            let value = value.unwrap_or_default();
            // (A new thing's UUID is another each time.)
            let value = match fio_logic::values::is_uuid(&value) {
                true => "a UUID".into(),
                false => value,
            };
            told.push(format!("{who}.{output}({value})@{t}"));
        }
        told.extend(
            g.console_commands
                .drain(..)
                .map(|c| format!("console {c:?}")),
        );
        if let Some(l) = g.level_change.take() {
            told.push(format!(
                "to {:?} at {:?}",
                l.target_map, l.destination_spawn
            ));
        }
        let play = |r: &fio_sim::sounds::SoundRequest| match r {
            fio_sim::sounds::SoundRequest::Play(p) => format!("sound {}@{t}", p.file),
            _ => format!("the sound stops@{t}"),
        };
        told.extend(s.take_sounds().iter().map(play));
    }
    assert_eq!(s.gameplay.state.unported_inputs, 0, "{kind}.{input:?}");

    let mut is = BTreeMap::new();
    let mut note = |who: &str, key: &str, v: String| drop(is.insert(format!("{who}.{key}"), v));
    let place = |p: [f64; 3]| p.map(|v| format!("{:.1}", v + 0.0)).join(" ");
    let mut new = BTreeMap::new();
    for r in 0..w.brushes.len() {
        let rec = &w.brushes.records[r];
        let who = rec.get("name").and_then(Value::as_str).unwrap();
        for (k, v) in rec.iter().filter(|(k, _)| !k.starts_with('_')) {
            note(who, k, fio_json::dumps_compact(v));
        }
        if let Some(p) = s.gameplay.state.movers.position_of(w.brushes.handle(r)) {
            note(who, "is at", place(p));
        }
    }
    for r in 0..w.things.len() {
        let rec = &w.things.props[r];
        let id = rec.get("id").and_then(Value::as_str).unwrap_or("");
        if fio_logic::values::is_uuid(id) {
            *new.entry(w.things.kind[r].to_string()).or_insert(0) += 1;
            continue;
        }
        let who = w.things.names[r].to_string();
        for (k, v) in rec.iter().filter(|(k, _)| !k.starts_with('_')) {
            note(&who, k, fio_json::dumps_compact(v));
        }
        note(&who, "is at", place(w.things.pos[r].to_array()));
        let entity = s
            .entity_index()
            .lookup(ObjectRef::Thing(w.things.handle(r)));
        for (k, v) in entity
            .and_then(|e| s.entity_index().logic_data(e))
            .into_iter()
            .flat_map(|d| d.iter())
        {
            note(
                &who,
                &format!("[{k}]"),
                fio_json::dumps_compact(&v.to_json()),
            );
        }
    }
    for (kind, n) in new {
        note("new", &kind, n.to_string());
    }
    note("player", "health", s.player_health().to_string());
    s.stop(&mut w);
    (told, is)
}

fn table() -> String {
    let mut w = world("brush");
    let s = PlaySession::start(&mut w).expect("a PlayerStart");
    let audit = s.gameplay.io.audit_io_coverage();
    assert!(
        audit.unimplemented_inputs.is_empty(),
        "{:?}",
        audit.unimplemented_inputs
    );
    let keys = s.gameplay.io.handler_keys();
    let mut kinds: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (kind, input) in keys {
        kinds
            .entry(kind.to_string())
            .or_default()
            .push(input.to_string());
    }
    drop(s);
    let kinds: Vec<_> = kinds.into_iter().collect();
    let tables = fio_par::map(&kinds, 2, |(kind, inputs)| {
        let mut out = String::new();
        let mut inputs = inputs.clone();
        inputs.sort();
        let (as_told, as_is) = play(kind, None);
        for input in &inputs {
            for parameter in std::iter::once(&"").chain(given(kind, input)) {
                let (mut told, is) = play(kind, Some((input, parameter)));
                // What happens without it too is not of its doing.
                for t in &as_told {
                    if let Some(i) = told.iter().position(|x| x == t) {
                        told.remove(i);
                    } else {
                        told.push(format!("no {t}"));
                    }
                }
                for k in as_is
                    .keys()
                    .chain(is.keys().filter(|k| !as_is.contains_key(*k)))
                {
                    let (a, b) = (as_is.get(k), is.get(k));
                    if a != b {
                        let word =
                            |v: Option<&String>| v.map_or("unset".to_string(), String::clone);
                        told.push(format!("{k}: {} -> {}", word(a), word(b)));
                    }
                }
                let did = match told.is_empty() {
                    true => "nothing".into(),
                    false => told.join("; "),
                };
                writeln!(out, "{kind}.{input}({parameter}): {did}").unwrap();
            }
        }
        out
    });
    tables.concat()
}

#[test]
fn every_input_does_what_is_written_down() {
    let path = workspace_root().join("tests/diff/io_table.txt");
    let now = table();
    assert!(now.lines().count() > 300);
    if std::env::var_os("FIO_DIFF_BLESS").is_some() {
        std::fs::write(&path, now).unwrap();
        return;
    }
    let was = std::fs::read_to_string(&path)
        .unwrap_or_default()
        .replace('\r', "");
    let line = |t: &str| -> BTreeMap<String, String> {
        let split = |l: &str| {
            l.split_once("): ")
                .map(|(a, b)| (a.to_string(), b.to_string()))
        };
        t.lines().filter_map(split).collect()
    };
    let (was, now) = (line(&was), line(&now));
    let mut wrong = Vec::new();
    for k in was
        .keys()
        .chain(now.keys().filter(|k| !was.contains_key(*k)))
    {
        if was.get(k) != now.get(k) {
            let of = |m: &BTreeMap<String, String>| m.get(k).cloned().unwrap_or("(none)".into());
            wrong.push(format!(
                "{k}):\n    was: {}\n    now: {}",
                of(&was),
                of(&now)
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "{} inputs do another thing than is written down (tests/diff/io_table.txt):\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

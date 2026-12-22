//! Savegames: a running session saved to a document, the document read back
//! and put over a session, and what then happens tick by tick.

use fio_diff::{load_world, workspace_root};
use fio_format::savegame as doc;
use fio_json::{Map, Value};
use fio_sim::input::TickInput;
use fio_sim::session::PlaySession;
use fio_world::World;

const AT: &str = "2026-12-21T10:00:00";

fn root() -> std::path::PathBuf {
    workspace_root().join("..")
}

/// Every place two values differ, as `path: a != b`. Numbers are compared as
/// numbers (`0` is `0.0`), bit for bit under `platform-libm` and closely
/// without it.
fn differences(at: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for (k, v) in x.iter() {
                match y.get(k) {
                    Some(w) => differences(&format!("{at}.{k}"), v, w, out),
                    None => out.push(format!("{at}.{k}: {} != (none)", short(v))),
                }
            }
            for (k, w) in y.iter().filter(|(k, _)| !x.contains_key(k)) {
                out.push(format!("{at}.{k}: (none) != {}", short(w)));
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (i, (v, w)) in x.iter().zip(y).enumerate() {
                differences(&format!("{at}[{i}]"), v, w, out);
            }
        }
        (Value::Int(_) | Value::Float(_), Value::Int(_) | Value::Float(_)) => {
            let (x, y) = (a.as_f64().unwrap(), b.as_f64().unwrap());
            let near = at.ends_with(".clock") || !cfg!(feature = "platform-libm");
            let slack = if near { 1e-4 * x.abs().max(1.0) } else { 0.0 };
            if (x - y).abs() > slack {
                out.push(format!("{at}: {x:?} != {y:?}"));
            }
        }
        _ if a == b => {}
        _ => out.push(format!("{at}: {} != {}", short(a), short(b))),
    }
}

fn short(v: &Value) -> String {
    let mut s = fio_json::dumps_compact(v);
    if s.len() > 120 {
        s = s.chars().take(120).collect();
    }
    s
}

fn assert_same(what: &str, a: &Map, b: &Map) {
    let mut d = Vec::new();
    differences("", &comparable(a.clone()), &comparable(b.clone()), &mut d);
    d.truncate(20);
    assert!(d.is_empty(), "{what}:\n  {}", d.join("\n  "));
}

/// The document through its file form: written, read and validated.
fn through_text(save: &Map) -> Map {
    let text = fio_json::dumps(&Value::Object(save.clone()), &doc::save_layout());
    doc::read_text("test.fiosave", &text).expect("a valid save")
}

/// The scripted tick of `emit_trace_fixtures.py`, the monsters' turn
/// included.
fn tick(s: &mut PlaySession, w: &mut World, t: u64) {
    s.step(w, &TickInput::trace_play(t));
    s.step_monster_ai(w);
}

/// `normalize_base_level(raw)`: the map as an untouched load holds it.
fn base_of(w: &World) -> Value {
    let mut base = w.to_level();
    doc::forget_runtime_data(&mut base);
    base
}

/// What only one side's saves hold taken out: `rust` and the index in
/// `moving_brushes`, a leaf's side, the texture lights Rust has not, the `_`
/// keys Python's props gather, an investigation's tick (it names a tick of
/// the session that saved) and an empty warning.
fn comparable(mut save: Map) -> Value {
    save.remove("saved_at");
    let level = |level: Option<&mut Value>| {
        let Some(level) = level.and_then(Value::as_object_mut) else {
            return;
        };
        for b in level
            .get_mut("brushes")
            .and_then(Value::as_array_mut)
            .into_iter()
            .flatten()
        {
            if let Some(b) = b.as_object_mut() {
                b.retain(|k, v| !((k == "hidden" || k == "start_on") && !v.truthy()));
            }
        }
        let things = level.get_mut("things").and_then(Value::as_array_mut);
        for t in things.into_iter().flatten() {
            if let Some(p) = t
                .as_object_mut()
                .and_then(|t| t.get_mut("properties")?.as_object_mut())
            {
                // A flag that is off and one that is not there are the same.
                p.retain(|k, v| {
                    !(k.starts_with('_') || (k == "hidden" || k == "disabled") && !v.truthy())
                });
            }
        }
    };
    level(save.get_mut("level"));
    level(
        save.get_mut("delta")
            .and_then(Value::as_object_mut)
            .and_then(|d| d.get_mut("level")),
    );
    let Some(runtime) = save.get_mut("runtime").and_then(Value::as_object_mut) else {
        return Value::Object(save);
    };
    runtime.remove(fio_sim::savegame::RUST_KEY);
    let mut each = |key: &str, f: &dyn Fn(&mut Map)| {
        let states = runtime.get_mut(key).and_then(Value::as_object_mut);
        for (_, state) in states.into_iter().flat_map(|m| m.iter_mut()) {
            if let Some(state) = state.as_object_mut() {
                f(state);
            }
        }
    };
    each("moving_brushes", &|m| drop(m.remove("index")));
    each("door_states", &|m| drop(m.remove("swing_side")));
    each("monster_states", &|m| {
        if let Some(i) = m.get_mut("investigation").and_then(Value::as_object_mut) {
            i.remove("tick");
        }
        if m.get("patrol_warn_missing").and_then(Value::as_str) == Some("") {
            m.remove("patrol_warn_missing");
        }
    });
    if let Some(t) = runtime
        .get_mut("texture_lights")
        .and_then(Value::as_object_mut)
    {
        t.remove("lights");
    }
    Value::Object(save)
}

/// The tick `emit_savegame_fixtures.py` saves at.
const SAVE_AT: u64 = 151;

/// The maps of `emit_savegame_fixtures.py`.
const MAPS: [&str; 15] = [
    "Elevator_Test",
    "Office_Floor",
    "MonsterTest",
    "gravity_test",
    "Lift_1970s_Test",
    "Key_Test",
    "portal_test_moving",
    "button_test",
    "Topdown_example",
    "Spawner_Test",
    "conference_room",
    "Reel_To_Reel_Test",
    "gui_control_test",
    "Email_Terminals_Test",
    "Projector_Test",
];

fn fixture(name: &str) -> std::path::PathBuf {
    workspace_root().join("diff/fixtures/savegame").join(name)
}

struct Play {
    file: String,
    base: Value,
    world: World,
    session: PlaySession,
}

impl Play {
    fn start(name: &str) -> Play {
        let file = format!("{name}.json");
        let mut world = load_world(&root().join("maps").join(&file)).expect("the map loads");
        let base = base_of(&world);
        let session = PlaySession::start(&mut world).expect("Play starts");
        Play {
            file,
            base,
            world,
            session,
        }
    }

    fn play(&mut self, from: u64, to: u64) {
        for t in from..=to {
            tick(&mut self.session, &mut self.world, t);
        }
    }

    fn full(&mut self) -> Map {
        self.session.capture_save(&self.world, &self.file, AT)
    }

    fn delta(&mut self) -> Map {
        let full = self.full();
        doc::with_mode(full, doc::SAVE_MODE_DELTA, Some(&self.base))
    }

    fn load(&mut self, save: Map) -> (&'static str, &'static str) {
        let plan =
            doc::plan(save, Some(&self.base), &self.file, false).expect("the save is accepted");
        let report = (plan.mode, plan.warning);
        self.session.restore_save(&mut self.world, plan);
        report
    }
}

/// A map's texture lights write the colour of the lights they feed, which
/// Rust does not do: those lights are in Python's delta only.
fn drop_texture_lights(save: &mut Map) {
    let fed: Vec<String> = save
        .get("runtime")
        .and_then(|r| r.get("texture_lights")?.get("lights")?.as_object())
        .map(|m| m.iter().map(|(k, _)| k.to_string()).collect())
        .unwrap_or_default();
    let things = save.get_mut("delta").and_then(|d| {
        d.as_object_mut()?
            .get_mut("level")?
            .as_object_mut()?
            .get_mut("things")?
            .as_array_mut()
    });
    if let Some(things) = things {
        things.retain(|t| !doc::thing_record_id(t).is_some_and(|id| fed.iter().any(|f| f == id)));
    }
}

/// The save is loaded into a new session, which then plays as Python's does
/// from the same save.
fn plays_on_as_python(dir: &str, name: &str) {
    let mut play = Play::start(name);
    let mut saved = doc::read(fixture(&format!("{dir}{name}.fiosave"))).expect("a valid save");
    // What Python makes nothing of: with it the restored session is the one
    // that was saved, rather than what Python makes of the save.
    saved
        .get_mut("runtime")
        .and_then(Value::as_object_mut)
        .expect("runtime")
        .remove(fio_sim::savegame::RUST_KEY);
    assert_eq!(play.load(saved), (doc::SAVE_MODE_DELTA, ""), "{name}");
    let path = fixture(&format!("{dir}{name}.after.json"));
    let after = fio_json::parse_bytes(&std::fs::read(&path).expect("fixture")).expect("json");
    let states = after
        .get("states")
        .and_then(Value::as_array)
        .expect("states");
    let mut at = SAVE_AT;
    for state in states {
        let to = state.get("tick").and_then(Value::as_i64).expect("tick") as u64;
        if name == "Email_Terminals_Test" && to > SAVE_AT + 60 {
            // The pile of terminals leaves Python's at tick 198 with or
            // without a save (`diff/trace_parity.json`).
            break;
        }
        if name == "Office_Floor" && dir == "rust/" && to > SAVE_AT {
            // In Python the leaf moves one tick into the player before it
            // gives way; here it does not.
            break;
        }
        play.play(at + 1, to);
        at = to;
        let mut want = state
            .get("save")
            .and_then(Value::as_object)
            .expect("save")
            .clone();
        drop_texture_lights(&mut want);
        if to == SAVE_AT && name == "Office_Floor" {
            // A stopped leaf is drawn at its turn from the load on: Python
            // turns it on the next tick.
            let doors = want
                .get_mut("runtime")
                .and_then(|r| r.as_object_mut()?.get_mut("moving_brushes"));
            let id = "3597a55e-5c09-5ece-ac64-7d85db8b0a29";
            let leaf = doors
                .and_then(|d| d.as_object_mut()?.get_mut(id)?.as_object_mut())
                .expect("the leaf");
            assert_eq!(leaf.get("rot").and_then(Value::as_f64), Some(0.0));
            let turn = if dir.is_empty() {
                1.9894367886486917
            } else {
                -1.9894367886486917
            };
            leaf.insert("rot", Value::Float(turn));
        }
        assert_same(
            &format!("{dir}{name}, {} ticks after the load", to - SAVE_AT),
            &want,
            &play.delta(),
        );
    }
}

/// Bit for bit where the maths is the platform's.
#[test]
fn a_save_is_the_one_python_makes_at_the_same_moment() {
    for name in MAPS {
        let mut play = Play::start(name);
        play.play(1, SAVE_AT);
        let mut want = doc::read(fixture(&format!("{name}.fiosave"))).expect("a valid save");
        drop_texture_lights(&mut want);
        if name == "Office_Floor" {
            // A leaf waiting for the player to move is saved as opening:
            // Python saves it stopped, where it would stay for good.
            let doors = want
                .get_mut("runtime")
                .and_then(|r| r.as_object_mut()?.get_mut("door_states"));
            let door = doors
                .and_then(|d| d.as_object_mut()?.get_mut("92")?.as_object_mut())
                .expect("door 92");
            assert_eq!(door.get("state").and_then(Value::as_str), Some("stopped"));
            door.insert("state", Value::Str("opening".into()));
        }
        assert_same(name, &want, &play.delta());
        if let Some(dir) = std::env::var_os("FIO_SAVEGAME_OUT") {
            let save = play.delta();
            doc::write(
                std::path::Path::new(&dir).join(format!("{name}.fiosave")),
                &save,
            )
            .expect("written");
        }
    }
}

#[test]
fn a_python_save_plays_on_as_it_does_in_python() {
    for name in MAPS {
        plays_on_as_python("", name);
    }
}

/// Python read, accepted and restored these, and played on from them
/// (`emit_savegame_fixtures.py --rust`).
#[test]
fn a_rust_save_plays_on_as_it_does_in_python() {
    for name in MAPS {
        plays_on_as_python("rust/", name);
    }
}

/// The saves Python was given are the ones Rust makes.
#[test]
fn the_saves_python_was_given_are_todays() {
    for name in MAPS {
        let mut play = Play::start(name);
        play.play(1, SAVE_AT);
        let was = doc::read(fixture(&format!("rust/{name}.fiosave"))).expect("a valid save");
        let mut d = Vec::new();
        differences(
            "",
            &Value::Object(was),
            &Value::Object(through_text(&play.delta())),
            &mut d,
        );
        assert!(d.is_empty(), "{name}: {d:#?}");
    }
}
/// Maps where something in the first seconds is not put back exactly, and
/// Python does not either: compared as they are at the load, not after it.
const APART: [(&str, &str); 6] = [
    (
        "Angled_Brush_Test",
        "a body in the air: a restore stops it, as Python's does",
    ),
    ("DevTest", "a body in the air"),
    ("Email_Terminals_Test", "bodies moving"),
    ("Lift_1970s_Test", "a body in the air"),
    ("gravity_test", "bodies in the air"),
    (
        "_SHOWCASE",
        "a cinematic, which a load ends (in Python the new session has none)",
    ),
];
/// The sky cycle writes its lights as their value drifts far enough: a
/// restore writes them at once, so that they are nearer than they were.
const DAYLIGHT: &str = "conference_room";
/// Too big to compare tick by tick, or without a player start.
const SKIPPED: [&str; 3] = ["Office_1970s", "Glass_Test", "Light_Test"];

fn daylight(save: &mut Map) {
    let things = save
        .get_mut("level")
        .and_then(|l| l.as_object_mut()?.get_mut("things")?.as_array_mut());
    for t in things.expect("things") {
        let Some(t) = t.as_object_mut() else { continue };
        if t.get("type").and_then(Value::as_str) == Some("light_volume") {
            let p = t
                .get_mut("properties")
                .and_then(Value::as_object_mut)
                .expect("properties");
            p.remove("colour");
            p.remove("intensity");
        }
    }
}

/// Save, restore into a new session of the same map, and play both on: the
/// restored one does what the uninterrupted one does, bit for bit, in every
/// value a save holds. (The shared `random` generator is not saved, by
/// either engine: it is handed over here.)
#[test]
fn a_restored_session_plays_on_as_one_never_interrupted() {
    let mut names: Vec<String> = std::fs::read_dir(root().join("maps"))
        .expect("maps")
        .flatten()
        .filter_map(|e| {
            Some(
                e.file_name()
                    .to_string_lossy()
                    .strip_suffix(".json")?
                    .to_string(),
            )
        })
        .filter(|n| !SKIPPED.contains(&n.as_str()))
        .collect();
    names.sort();
    assert!(names.len() > 30);
    for name in &names {
        for save_at in [SAVE_AT, 340] {
            let mut a = Play::start(name);
            a.play(1, save_at);
            let save = through_text(&a.full());
            let mut b = Play::start(name);
            assert_eq!(b.load(save), (doc::SAVE_MODE_FULL, ""));
            b.session.monsters.combat.rng = a.session.monsters.combat.rng.clone();
            let ticks = if APART.iter().any(|(n, _)| n == name) {
                0
            } else {
                100
            };
            for t in save_at..=save_at + ticks {
                if t > save_at {
                    a.play(t, t);
                    b.play(t, t);
                }
                if (t - save_at) % 5 > 1 {
                    continue;
                }
                let (mut x, mut y) = (a.full(), b.full());
                if name == DAYLIGHT {
                    daylight(&mut x);
                    daylight(&mut y);
                }
                assert_same(
                    &format!("{name} saved at {save_at}, {} ticks later", t - save_at),
                    &x,
                    &y,
                );
            }
        }
    }
}

const A: &str = "00000000-0000-4000-8000-0000000000";

/// A room with one of everything a save has to put back.
fn everything() -> Value {
    let brush = |n: &str, id: &str, pos: &str, size: &str, more: &str| {
        format!(r#"{{"name":"{n}","id":"{A}{id}","pos":{pos},"size":{size}{more}}}"#)
    };
    let thing = |kind: &str, n: &str, id: &str, pos: &str, props: &str, io: &str| {
        format!(
            r#"{{"type":"{kind}","pos":{pos},"properties":{{"type":"{kind}","name":"{n}","id":"{A}{id}"{props}}},"io_connections":[{io}]}}"#
        )
    };
    let wire = |output: &str,
                target: &str,
                input: &str,
                parameter: &str,
                delay: f64,
                once: bool| {
        format!(
            r#"{{"output":"{output}","target":"{target}","input":"{input}","parameter":"{parameter}","delay":{delay:?},"fire_once":{once}}}"#
        )
    };
    let zone = format!(
        r#","is_trigger":true,"trigger_type":"Multiple","io_connections":[{}]"#,
        wire("OnTrigger", "Zone_Lamp", "Toggle", "", 0.0, false)
    );
    let once = format!(
        r#","is_trigger":true,"trigger_type":"Once","io_connections":[{}]"#,
        wire("OnTrigger", "Once_Lamp", "Toggle", "", 0.0, false)
    );
    let brushes = [
        brush("floor", "01", "[0,-16,0]", "[4096,32,4096]", ""),
        brush(
            "Door",
            "02",
            "[600,64,0]",
            "[16,128,128]",
            r#","is_door":true,"speed":20,"distance":120,"open_time":2.0"#,
        ),
        brush(
            "Swing",
            "03",
            "[600,64,400]",
            "[16,128,128]",
            r#","is_door":true,"door_mode":"swing","door_speed":20"#,
        ),
        brush(
            "Lift",
            "04",
            "[-600,16,0]",
            "[64,16,64]",
            r#","is_mover":true,"start_on":true,"speed":30,"distance":160"#,
        ),
        brush(
            "Tram",
            "05",
            "[-600,16,400]",
            "[64,16,64]",
            r#","is_mover":true,"start_on":true,"speed":80,"path_target":"N1""#,
        ),
        brush(
            "Spinner",
            "06",
            "[-600,16,-400]",
            "[64,16,64]",
            r#","is_mover":true,"start_on":true,"rotate":true,"speed":35"#,
        ),
        brush("Zone", "07", "[0,64,0]", "[512,256,512]", &zone),
        brush("Once_Zone", "08", "[0,64,0]", "[400,256,400]", &once),
        brush("Wall", "09", "[0,64,900]", "[128,128,16]", ""),
        brush(
            "Pull",
            "10",
            "[1200,256,1200]",
            "[512,512,512]",
            r#","is_gravity_volume":true,"gravity_direction":"east","gravity_blend_time":0.5"#,
        ),
        brush("Pull_Wall", "11", "[1472,256,1200]", "[32,512,512]", ""),
    ];
    let drum =
        r#","render_mode":"model","model_path":"Oil_Drum.obj","gravity":false,"no_collision":true"#;
    let things = [
        thing(
            "playerstart",
            "Start",
            "20",
            "[0,40,0]",
            r#","angle":0"#,
            "",
        ),
        thing(
            "logic_timer",
            "Clock",
            "21",
            "[0,300,0]",
            r#","interval":0.7,"timer_enabled":true,"start_on":true"#,
            &[
                wire("OnTimer", "Late_Lamp", "Toggle", "", 1.5, false),
                wire("OnTimer", "First_Lamp", "Toggle", "", 0.0, true),
                wire("OnTimer", "Store", "Increment", "count,1", 0.0, false),
            ]
            .join(","),
        ),
        thing(
            "light",
            "Late_Lamp",
            "22",
            "[100,200,0]",
            r#","state":"off""#,
            "",
        ),
        thing(
            "light",
            "First_Lamp",
            "23",
            "[200,200,0]",
            r#","state":"off""#,
            "",
        ),
        thing(
            "light",
            "Zone_Lamp",
            "24",
            "[300,200,0]",
            r#","state":"off""#,
            "",
        ),
        thing(
            "light",
            "Once_Lamp",
            "25",
            "[400,200,0]",
            r#","state":"off""#,
            "",
        ),
        thing(
            "light",
            "Fader",
            "26",
            "[500,200,0]",
            r#","intensity":2.0"#,
            "",
        ),
        thing(
            "light",
            "Gate_Lamp",
            "27",
            "[500,200,100]",
            r#","state":"off""#,
            "",
        ),
        thing(
            "logic_gate",
            "Gate",
            "28",
            "[0,300,50]",
            r#","logic_type":"AND""#,
            &[
                wire("OnTrue", "Gate_Lamp", "TurnOn", "", 0.0, false),
                wire("OnUnused", "Gate", "Trigger", "a", 0.0, false),
            ]
            .join(","),
        ),
        thing(
            "logic_state",
            "Store",
            "29",
            "[0,300,100]",
            r#","store_name":"tally""#,
            "",
        ),
        thing(
            "path_node",
            "N1",
            "30",
            "[-600,16,400]",
            r#","next_node":"N2","wait_time":0.5"#,
            "",
        ),
        thing(
            "path_node",
            "N2",
            "31",
            "[-600,116,600]",
            r#","next_node":"N1","wait_time":0.5"#,
            "",
        ),
        thing(
            "prop",
            "Valve",
            "32",
            "[0,40,600]",
            &format!(
                r#"{drum},"rotate_axis":"y","rotate_enabled":true,"rotate_autostart":true,"rotate_speed":50"#
            ),
            "",
        ),
        thing(
            "prop_physics",
            "Barrel",
            "33",
            "[-900,0,900]",
            &format!(r#"{drum},"explosive":true,"explosive_health":20,"burn_time":4.0,"debris":0"#),
            "",
        ),
        thing(
            "prop_physics",
            "Burnt",
            "34",
            "[-900,0,-900]",
            &format!(
                r#"{drum},"explosive":true,"explosive_health":20,"burn_time":0.5,"debris":0,"wreck":"husk""#
            ),
            "",
        ),
        thing(
            "prop_physics",
            "Shells",
            "35",
            "[0,48,4]",
            r#","render_mode":"billboard","collect_enabled":true,"collect_type":"ammo","collect_value":9,"collect_respawns":true,"collect_respawn_time":6.0"#,
            "",
        ),
        thing(
            "prop_physics",
            "Shotgun",
            "36",
            "[0,48,6]",
            r#","render_mode":"billboard","collect_enabled":true,"collect_type":"item","collect_item":"gun2""#,
            "",
        ),
        thing(
            "prop_physics",
            "Card",
            "37",
            "[0,48,-4]",
            r#","render_mode":"billboard","collect_enabled":true,"collect_type":"key","collect_key_name":"red""#,
            "",
        ),
        thing(
            "monster",
            "Guard",
            "38",
            "[-300,96,1000]",
            r#","awake":true,"damage":3,"health":400"#,
            "",
        ),
        thing(
            "monster",
            "Walker",
            "39",
            "[900,96,-900]",
            r#","patrol":true,"patrol_target":"P1","patrol_mode":"loop","sight":50"#,
            "",
        ),
        thing(
            "path_node",
            "P1",
            "40",
            "[900,64,-600]",
            r#","next_node":"P2","wait_time":0.4"#,
            "",
        ),
        thing(
            "path_node",
            "P2",
            "41",
            "[600,64,-900]",
            r#","next_node":"P1""#,
            "",
        ),
        thing(
            "monster",
            "Faller",
            "42",
            "[1100,256,1200]",
            r#","awake":false,"wake_on_sight":false"#,
            "",
        ),
    ];
    let text = format!(
        r#"{{"mass_unit":"kg","brushes":[{}],"things":[{}]}}"#,
        brushes.join(","),
        things.join(",")
    );
    fio_json::parse(&text).expect("json")
}

impl Play {
    fn everything() -> Play {
        let mut world = fio_diff::load_world_doc(&everything()).expect("the map loads");
        let base = base_of(&world);
        let session = PlaySession::start(&mut world).expect("Play starts");
        Play {
            file: "everything.json".into(),
            base,
            world,
            session,
        }
    }

    fn fire(&mut self, target: &str, input: &str, parameter: &str) {
        self.session
            .fire_input(&mut self.world, target, input, parameter);
    }

    /// The script: what the player does, and what the map is told.
    fn script(&mut self, from: u64, to: u64) {
        for t in from..=to {
            match t {
                5 => {
                    self.fire("Door", "Open", "");
                    self.fire("Swing", "Open", "");
                    self.fire("Gate", "Trigger", "a");
                    self.fire("Burnt", "Damage", "30");
                }
                100 => self.fire("Barrel", "Damage", "17"),
                130 => self.fire("Fader", "FadeOut", "3.0"),
                250 => self.fire("Gate", "Trigger", "b"),
                _ => {}
            }
            let input = TickInput {
                keys: if t % 80 > 40 {
                    fio_sim::input::Keys::S
                } else {
                    fio_sim::input::Keys::W
                },
                shoot: t % 37 == 0,
                ..Default::default()
            };
            self.session.step(&mut self.world, &input);
            self.session.step_monster_ai(&mut self.world);
        }
    }
}

fn runtime<'a>(save: &'a Map, key: &str) -> &'a Value {
    save.get("runtime")
        .and_then(|r| r.get(key))
        .unwrap_or_else(|| panic!("no {key}"))
}

fn rust<'a>(save: &'a Map, key: &str) -> &'a Value {
    runtime(save, "rust")
        .get(key)
        .unwrap_or_else(|| panic!("no rust.{key}: {:?}", runtime(save, "rust")))
}

/// Every runtime at once, each in the middle of something when the save is
/// made, against the session that was never interrupted. Also the `rust`
/// block, but for its clock.
#[test]
fn every_runtime_carries_on() {
    for save_at in [150, 151, 187] {
        let mut a = Play::everything();
        a.script(1, save_at);
        let save = a.full();
        // The save has something of each.
        for key in [
            "weapons",
            "collected_keys",
            "fired_once_triggers",
            "door_states",
            "mover_states",
            "monster_states",
            "timer_states",
            "pending_io_events",
            "moving_brushes",
            "rotations",
            "explosions",
            "mover_path_states",
        ] {
            assert!(runtime(&save, key).truthy(), "{key} is empty");
        }
        for key in [
            "gate_inputs",
            "light_fades",
            "light_nominal",
            "respawns",
            "fired_connections",
            "last_shot",
            "noises",
        ] {
            assert!(rust(&save, key).truthy(), "rust.{key} is empty");
        }
        assert!(rust(&save, "triggers")
            .get("contacts")
            .is_some_and(Value::truthy));
        let doors = runtime(&save, "door_states");
        assert_eq!(
            doors
                .get("1")
                .and_then(|d| d.get("state"))
                .and_then(Value::as_str),
            Some("opening")
        );
        let blasts = runtime(&save, "explosions");
        assert!(
            blasts.get("burning").is_some_and(Value::truthy),
            "{blasts:?}"
        );
        assert!(blasts.get("husks").is_some_and(Value::truthy), "{blasts:?}");
        let faller = runtime(&save, "monster_states")
            .get(&format!("{A}42"))
            .expect("the faller's state");
        assert!(faller.get("gravity_vel").is_some());

        let mut b = Play::everything();
        // Not a fresh one: the save undoes what has happened here.
        b.script(1, 60);
        b.load(through_text(&save));
        b.session.monsters.combat.rng = a.session.monsters.combat.rng.clone();
        for t in save_at..save_at + 400 {
            if t > save_at {
                a.script(t, t);
                b.script(t, t);
            }
            let (mut x, mut y) = (a.full(), b.full());
            for save in [&mut x, &mut y] {
                // An explosion's flames are the session's own, with new ids.
                let level = save
                    .get_mut("level")
                    .and_then(Value::as_object_mut)
                    .expect("level");
                let things = level
                    .get_mut("things")
                    .and_then(Value::as_array_mut)
                    .expect("things");
                things.retain(|t| doc::thing_record_id(t).is_some_and(|id| id.starts_with(A)));
                // The husk was thrown into the air: a body, which a restore
                // stops where it is.
                for t in things
                    .iter_mut()
                    .filter(|t| doc::thing_record_id(t).is_some_and(|id| id.ends_with("34")))
                {
                    let t = t.as_object_mut().expect("a thing");
                    t.remove("pos");
                    t.get_mut("properties")
                        .and_then(Value::as_object_mut)
                        .expect("properties")
                        .remove("rotation");
                }
            }
            // The keys Python knows, then Rust's own but for the times.
            assert_same(
                &format!("saved at {save_at}, {} ticks later", t - save_at),
                &x,
                &y,
            );
            for save in [&mut x, &mut y] {
                let runtime = save
                    .get_mut("runtime")
                    .and_then(Value::as_object_mut)
                    .expect("runtime");
                let rust = runtime
                    .get_mut("rust")
                    .and_then(Value::as_object_mut)
                    .expect("rust");
                let now = rust.get("clock").and_then(Value::as_f64).expect("clock");
                for n in rust
                    .get_mut("noises")
                    .and_then(Value::as_array_mut)
                    .into_iter()
                    .flatten()
                {
                    let age = now - n.get("time").and_then(Value::as_f64).expect("time");
                    n.as_object_mut()
                        .expect("a noise")
                        .insert("time", Value::Int((age * 60.0).round() as i64));
                }
                let shot = now
                    - rust
                        .get("last_shot")
                        .and_then(Value::as_f64)
                        .expect("last_shot");
                rust.insert("last_shot", Value::Int((shot * 60.0).round() as i64));
                rust.remove("clock");
                rust.remove("ticks");
            }
            let mut d = Vec::new();
            differences("rust", runtime(&x, "rust"), runtime(&y, "rust"), &mut d);
            assert!(
                d.is_empty(),
                "saved at {save_at}, {} ticks later: {d:#?}",
                t - save_at
            );
        }
    }
}

/// The save without what the session has made since (an explosion's flames):
/// a load leaves that, as Python's does.
fn own(name: &str, mut save: Map) -> Map {
    if name == "everything" {
        let things = save
            .get_mut("level")
            .and_then(|l| l.as_object_mut()?.get_mut("things")?.as_array_mut());
        things
            .expect("things")
            .retain(|t| doc::thing_record_id(t).is_some_and(|id| id.starts_with(A)));
    }
    save
}

/// A delta over the base map gives what the full save gives, in a session
/// that has gone its own way since; so does `both`, by its delta, and by its
/// full half where the map is another one.
#[test]
fn a_delta_restores_what_a_full_save_does() {
    let mut plays: Vec<(&str, Play)> = vec![("everything", Play::everything())];
    for name in [
        "Elevator_Test",
        "MonsterTest",
        "gui_screens_test",
        "gravity_test",
        "Terrain_Test_small",
        "Portal_Test",
    ] {
        plays.push((name, Play::start(name)));
    }
    for (name, mut play) in plays {
        let to = |p: &mut Play, from, to| match name {
            "everything" => p.script(from, to),
            _ => p.play(from, to),
        };
        to(&mut play, 1, 151);
        let full = own(name, through_text(&play.full()));
        let delta = through_text(&doc::with_mode(
            play.full(),
            doc::SAVE_MODE_DELTA,
            Some(&play.base),
        ));
        let both = through_text(&doc::with_mode(
            play.full(),
            doc::SAVE_MODE_BOTH,
            Some(&play.base),
        ));
        assert!(
            fio_json::dumps_compact(&Value::Object(delta.clone())).len()
                < fio_json::dumps_compact(&Value::Object(full.clone())).len()
        );
        let mut got = Vec::new();
        for (save, mode) in [
            (full.clone(), doc::SAVE_MODE_FULL),
            (delta, doc::SAVE_MODE_DELTA),
            (both.clone(), doc::SAVE_MODE_DELTA),
        ] {
            to(&mut play, 152, 260);
            assert_eq!(play.load(save), (mode, ""), "{name}");
            got.push(own(name, play.full()));
        }
        for (i, g) in got.iter().enumerate() {
            assert_same(&format!("{name}: load {i}"), &full, g);
        }
        // Another map's `both`: the fallback, with the warning.
        let plan = doc::plan(both, None, "other.json", false).expect("accepted");
        assert_eq!(
            (plan.mode, plan.warning),
            (
                doc::SAVE_MODE_FULL,
                "base map incompatible; restored from the full fallback snapshot"
            )
        );
        play.session.restore_save(&mut play.world, plan);
        assert_same(name, &full, &own(name, play.full()));
    }
}

/// Play's changes, a load's included, are undone at Stop to the letter.
#[test]
fn stop_after_a_load_gives_the_map_back() {
    let mut names = vec!["everything"];
    names.extend([
        "Elevator_Test",
        "MonsterTest",
        "gravity_test",
        "BigWorld_streaming_test",
        "conference_room",
    ]);
    names.extend([
        "Portal_Test",
        "Email_Terminals_Test",
        "gui_screens_test",
        "Office_Floor",
        "_SHOWCASE",
    ]);
    for name in names {
        let new = || {
            if name == "everything" {
                Play::everything()
            } else {
                Play::start(name)
            }
        };
        let to = |p: &mut Play, from, to| match name {
            "everything" => p.script(from, to),
            _ => p.play(from, to),
        };
        let mut a = new();
        to(&mut a, 1, 170);
        let save = through_text(&a.full());
        let mut world = match name {
            "everything" => fio_diff::load_world_doc(&everything()).expect("loads"),
            _ => load_world(&root().join("maps").join(format!("{name}.json"))).expect("loads"),
        };
        let before = fio_json::dumps_compact(&world.to_level());
        let mut s = PlaySession::start(&mut world).expect("Play starts");
        for t in 1..40 {
            tick(&mut s, &mut world, t);
        }
        s.restore_save(
            &mut world,
            doc::plan(save, None, "m", false).expect("accepted"),
        );
        for t in 40..80 {
            tick(&mut s, &mut world, t);
        }
        s.stop(&mut world);
        let after = world.to_level();
        if fio_json::dumps_compact(&after) != before {
            let mut d = Vec::new();
            differences("", &fio_json::parse(&before).expect("json"), &after, &mut d);
            d.truncate(10);
            panic!("{name}: {d:#?}");
        }
    }
}

/// On a streamed map everything away from the player is parked: hidden and
/// disabled by streaming, not by the game. A save says what the game had,
/// for each, and a load moves what is parked without waking it.
#[test]
fn a_streamed_map_saves_what_is_parked_as_it_was() {
    let mut a = Play::start("BigWorld_streaming_test");
    a.play(1, 60);
    let parked = |w: &World| {
        let marks =
            |m: &Map| m.contains_key("_bw_parked_hidden") || m.contains_key("_bw_parked_disabled");
        w.things.props.iter().filter(|p| marks(p)).count()
            + w.brushes.records.iter().filter(|b| marks(b)).count()
    };
    assert!(parked(&a.world) > 100, "{}", parked(&a.world));
    let save = through_text(&a.full());
    let level = save.get("level").expect("level");
    let records = |key: &str| {
        level
            .get(key)
            .and_then(Value::as_array)
            .expect("records")
            .iter()
    };
    let mut hidden = 0;
    for r in records("brushes").chain(records("things").filter_map(|t| t.get("properties"))) {
        let r = r.as_object().expect("a record");
        assert!(
            !r.keys()
                .any(|k| k.starts_with("_bw_") || k == "bw_active" || k == "_sim_tier"),
            "{r:?}"
        );
        hidden += usize::from(r.get("hidden").is_some_and(Value::truthy));
    }
    // What the map itself hides, and no more.
    let base = |key: &str| {
        a.base
            .get(key)
            .and_then(Value::as_array)
            .expect("records")
            .iter()
    };
    let authored = base("brushes").chain(base("things").filter_map(|t| t.get("properties")));
    assert_eq!(
        hidden,
        authored
            .filter(|r| r.get("hidden").is_some_and(Value::truthy))
            .count()
    );

    // A thing hidden by the game while its cell is parked stays hidden when
    // the cell comes in, and one shown stays shown.
    let mut save = save;
    let (mut far, mut at) = (String::new(), 0.0);
    let player = a.session.player.pos;
    for (r, p) in a.world.things.props.iter().enumerate() {
        let d = (a.world.things.pos[r].x - f64::from(player.x)).abs();
        if p.contains_key("_bw_parked_hidden") && d > at {
            (far, at) = (
                p.get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                d,
            );
        }
    }
    let things = save
        .get_mut("level")
        .and_then(|l| l.as_object_mut()?.get_mut("things")?.as_array_mut());
    for t in things.expect("things") {
        if doc::thing_record_id(t) == Some(far.as_str()) {
            let t = t.as_object_mut().expect("a thing");
            t.get_mut("properties")
                .and_then(Value::as_object_mut)
                .expect("props")
                .insert("hidden", Value::Bool(true));
        }
    }
    let mut b = Play::start("BigWorld_streaming_test");
    b.load(save);
    let of = |w: &World| {
        let r = w
            .things
            .props
            .iter()
            .position(|p| p.get("id").and_then(Value::as_str) == Some(far.as_str()));
        w.things.props[r.expect("there")].clone()
    };
    assert_eq!(
        of(&b.world).get("_bw_parked_hidden"),
        Some(&Value::Bool(true))
    );
    let r = b
        .world
        .things
        .props
        .iter()
        .position(|p| p.get("id").and_then(Value::as_str) == Some(far.as_str()));
    let at = b.world.things.pos[r.expect("there")];
    b.session.player.pos = fio_math::Vec3::new(at.x as f32, at.y as f32 + 200.0, at.z as f32);
    b.play(61, 90);
    let p = of(&b.world);
    assert!(
        !p.contains_key("_bw_parked_hidden"),
        "its cell is in: {p:?}"
    );
    assert_eq!(p.get("hidden"), Some(&Value::Bool(true)));
}

const WORLD: &str = "BigWorld_streaming_test";

impl Play {
    /// The Big World save of this moment, as its file has it.
    fn cells(&mut self) -> Map {
        let (full, base, identity) = self.session.capture_cells(&self.world, &self.file, AT);
        through_text(&doc::bigworld_save(full, &base, identity))
    }

    fn named(&self, name: &str) -> fio_world::ObjectRef {
        let row = self.world.things.names.iter().position(|n| **n == *name);
        fio_world::ObjectRef::Thing(self.world.things.handle(row.expect("there")))
    }

    fn brush(&self, id: &str) -> fio_world::ObjectRef {
        self.world.lookup_id(id).expect("there")
    }

    /// Play sets one key of an object's record.
    fn set(&mut self, o: fio_world::ObjectRef, key: &str, value: Value) {
        let log = self.session.write_log_mut();
        log.write_keys(&mut self.world, o, &[key], false, |m| {
            m.insert(key, value);
        });
    }

    fn put_player(&mut self, at: [f32; 3]) {
        self.session.player.pos = at.into();
    }

    /// `emit_bigworld_save_fixtures.py`'s `play`: things changed in the
    /// first cells, a jump far away, things changed there.
    fn tour(&mut self) {
        self.play(1, 20);
        self.set(
            self.brush("21ff32d5-cf79-409c-8011-dd9f80bac4c3"),
            "hidden",
            Value::Bool(true),
        );
        let tint = Value::vec3([0.25, 0.5, 0.75]);
        self.set(
            self.brush("2fe7b2b3-dddb-422d-a358-bc3c980436de"),
            "tint",
            tint,
        );
        self.set(self.named("grunt_28"), "health", Value::Int(7));
        self.set(self.named("grunt_19"), "dead", Value::Bool(true));
        self.set(self.named("grunt_19"), "health", Value::Int(0));
        self.play(21, 24);
        self.put_player([-5060.4, 260.0, 5131.9]);
        self.play(25, 40);
        self.set(
            self.brush("dac10c69-10d9-45f6-bd68-45ef6bb0bb8f"),
            "hidden",
            Value::Bool(true),
        );
        self.set(self.named("grunt_1"), "health", Value::Int(11));
        self.play(41, 44);
    }
}

/// A Big World save's changed records by id, each with its cell, and
/// without what `comparable` leaves out.
fn by_id(save: &Map) -> Value {
    let cells = save.get("cell_deltas").and_then(Value::as_object);
    let mut out: Vec<(String, Value)> = Vec::new();
    for (cell, records) in cells.expect("cells").iter() {
        let mut one = Map::new();
        one.insert("level", records.clone());
        let one = comparable(one);
        for (key, id) in [("things", "properties"), ("brushes", "")] {
            let list = one.get("level").and_then(|l| l.get(key)?.as_array());
            for r in list.into_iter().flatten() {
                let holder = if id.is_empty() { Some(r) } else { r.get(id) };
                let id = holder.and_then(|h| h.get("id")?.as_str()).expect("an id");
                let mut m = Map::new();
                m.insert("cell", Value::Str(cell.to_string()));
                m.insert("record", r.clone());
                out.push((id.to_string(), Value::Object(m)));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Value::Object(out.into_iter().collect())
}

fn assert_same_cells(what: &str, a: &Map, b: &Map) {
    let mut d = Vec::new();
    differences("", &by_id(a), &by_id(b), &mut d);
    d.truncate(20);
    assert!(d.is_empty(), "{what}:\n  {}", d.join("\n  "));
    assert_eq!(a.get("base_map"), b.get("base_map"), "{what}");
}

/// The delta made from the session's own account of what it changed is the
/// one made by comparing the whole world with the map file, filed by cell.
#[test]
fn a_big_world_save_holds_every_change_and_no_more() {
    let mut play = Play::start(WORLD);
    play.tour();
    let save = play.cells();
    let full = play.full();
    let whole = doc::compute_delta_level(&play.base, full.get("level").expect("level"));
    let cells = save
        .get("cell_deltas")
        .and_then(Value::as_object)
        .expect("cells");
    let mut d = Vec::new();
    let sorted = |v: &Value| {
        let mut m = Map::new();
        m.insert(
            "cell_deltas",
            Value::Object([("0,0", v.clone())].into_iter().collect()),
        );
        by_id(&m)
    };
    let strip = |mut v: Value| {
        for (_, m) in v.as_object_mut().expect("records").iter_mut() {
            m.as_object_mut().expect("a record").remove("cell");
        }
        v
    };
    let flat = Value::Object(doc::flatten_cell_deltas(cells));
    differences("", &strip(sorted(&whole)), &strip(sorted(&flat)), &mut d);
    assert!(d.is_empty(), "{d:?}");
    assert!(cells.len() >= 8, "{:?}", cells.keys().collect::<Vec<_>>());
    let mut identity = doc::base_map_identity(&play.base, &play.file);
    identity.insert("world_mode", Value::Str("bigworld".into()));
    assert_eq!(save.get("base_map"), Some(&Value::Object(identity)));
    assert!(save.get("level").is_none() && save.get("delta").is_none());
    if let Some(dir) = std::env::var_os("FIO_SAVEGAME_OUT") {
        let path = std::path::Path::new(&dir).join("bigworld.fiosave");
        doc::write(path, &save).expect("written");
    }
}

/// Python's Big World saves, from its session that keeps the world in
/// memory and from the one that streams it from disk: loaded into a new
/// session, and into one that has gone its own way, they give every record
/// they hold and nothing else.
#[test]
fn pythons_big_world_saves_load() {
    let mut fresh = Play::start(WORLD);
    let mut busy = Play::start(WORLD);
    busy.tour();
    for kind in ["ram", "disk"] {
        let saved = doc::read(fixture(&format!("bigworld/{kind}.fiosave"))).expect("valid");
        assert!(doc::is_bigworld(&saved));
        for (who, play) in [("fresh", &mut fresh), ("busy", &mut busy)] {
            // A change of its own that the save knows nothing about.
            play.set(play.named("grunt_30"), "health", Value::Int(3));
            assert_eq!(play.load(saved.clone()), (doc::SAVE_MODE_DELTA, ""));
            assert_same_cells(&format!("{who}, {kind}"), &saved, &play.cells());
            let at = saved
                .get("player")
                .and_then(|p| p.get("pos")?.as_vec3())
                .expect("a place");
            let is = play.session.player.pos;
            assert_eq!([is.x, is.y, is.z], at.map(|v| v as f32));
        }
    }
    let authored = World::to_level(
        &load_world(&root().join("maps").join(format!("{WORLD}.json"))).expect("loads"),
    );
    for play in [fresh, busy] {
        let mut world = play.world;
        play.session.stop(&mut world);
        assert_eq!(world.to_level(), authored);
    }
}

/// Both kinds of Python session took a Rust save, walked through its cells
/// and saved again (`emit_bigworld_save_fixtures.py --rust`).
#[test]
fn python_loads_a_rust_big_world_save() {
    let ours = doc::read(fixture("bigworld/rust.fiosave")).expect("valid");
    for kind in ["ram", "disk"] {
        let theirs = doc::read(fixture(&format!("bigworld/rust.{kind}.fiosave"))).expect("valid");
        assert_same_cells(kind, &ours, &theirs);
    }
    let mut play = Play::start(WORLD);
    play.tour();
    assert_same_cells("today's", &ours, &play.cells());
}

/// Another world's save is refused until the player insists, a changed
/// world's is taken with a warning, and an ordinary save of the map from
/// before is an ordinary save still.
#[test]
fn a_big_world_save_and_its_world() {
    let mut play = Play::start(WORLD);
    play.tour();
    let save = play.cells();
    let delta = through_text(&play.delta());
    let full = through_text(&play.full());
    let other = Play::start("Key_Test");
    let e = doc::plan(save.clone(), Some(&other.base), "Key_Test.json", false)
        .expect_err("refused")
        .to_string();
    assert_eq!(
        e,
        "this Big World save was made on a different world ('BigWorld_streaming_test.json'); load that world first"
    );
    assert!(doc::can_be_forced(&e));
    let plan = doc::plan(save.clone(), None, "Key_Test.json", true).expect("forced");
    let mut other = other;
    other.session.restore_save(&mut other.world, plan);
    other.play(1, 30);

    let mut changed = play.base.clone();
    let things = changed
        .as_object_mut()
        .and_then(|l| l.get_mut("things")?.as_array_mut());
    things.expect("things").pop();
    let plan = doc::plan(save.clone(), Some(&changed), &play.file, false).expect("accepted");
    assert_eq!(
        plan.warning,
        "base world changed since this save; applied by UUID, missing entities skipped"
    );

    for ordinary in [delta, full] {
        let mut b = Play::start(WORLD);
        b.play(1, 5);
        b.load(ordinary);
        assert_same_cells("an ordinary save", &save, &b.cells());
    }
}

/// Damaged, foreign and hostile files: refused with Python's words, or what
/// is wrong in them passed over; never a panic, never half a load.
#[test]
fn hostile_saves() {
    let refused = |text: &str| {
        doc::read_text("dir/x.fiosave", text)
            .expect_err("refused")
            .to_string()
    };
    assert_eq!(refused("{}"), "'dir/x.fiosave' is not a Fio save file");
    assert_eq!(refused("[1]"), "'dir/x.fiosave' is not a Fio save file");
    assert_eq!(
        refused(r#"{"fio_savegame":true,"save_version":99}"#),
        "save 'dir/x.fiosave' is version 99, newer than this build supports (v3)"
    );
    assert_eq!(
        refused(r#"{"fio_savegame":true,"save_version":"3"}"#),
        "'dir/x.fiosave' has an invalid save_version: '3'"
    );
    // A Big World save with nonsense for cells: what can be read of it.
    let cells = doc::read_text(
        "x",
        r#"{"fio_savegame":true,"save_version":3,"world_mode":"bigworld",
            "cell_deltas":{"0,0":{"things":[{"properties":{"id":"a"}}]},"x":{"brushes":[]},"1,1":{}}}"#,
    );
    let plan = doc::plan(cells.expect("valid"), None, "", false).expect("accepted");
    let kept = plan.levels[0].get("things").and_then(Value::as_array);
    assert_eq!(kept.map(Vec::len), Some(1));

    let mut play = Play::everything();
    play.script(1, 150);
    let save = play.full();
    // Another map's delta is refused, and only Yes to the prompt applies it.
    let delta = through_text(&play.delta());
    let other = Play::start("Key_Test");
    let e = doc::plan(delta.clone(), Some(&other.base), "Key_Test.json", false)
        .err()
        .expect("refused")
        .to_string();
    assert!(e.contains(doc::DIFFERENT_BASE), "{e}");
    let mut other = other;
    other.play(1, 5);
    other.session.restore_save(
        &mut other.world,
        doc::plan(delta, Some(&other.base), "Key_Test.json", true).expect("forced"),
    );
    other.play(6, 60);

    // Every value of the runtime and the player replaced by every sort of
    // nonsense: nothing panics, and Play goes on.
    let nonsense: Vec<Value> = [
        "null",
        "true",
        "-1",
        "1e308",
        "\"x\"",
        "[]",
        "[1,2]",
        "[\"a\",null,{}]",
        "{}",
        "{\"x\":{\"y\":[1]}}",
        "9223372036854775807",
    ]
    .iter()
    .map(|t| fio_json::parse(t).expect("json"))
    .collect();
    fn places(at: &mut Vec<String>, v: &Value, out: &mut Vec<Vec<String>>) {
        if at.len() > 1 {
            out.push(at.clone());
        }
        let Some(m) = v.as_object().filter(|_| at.len() < 5) else {
            return;
        };
        for (k, v) in m.iter() {
            at.push(k.to_string());
            places(at, v, out);
            at.pop();
        }
    }
    let mut all = Vec::new();
    for key in ["player", "runtime"] {
        places(
            &mut vec![key.to_string()],
            save.get(key).expect("there"),
            &mut all,
        );
    }
    assert!(all.len() > 150, "{}", all.len());
    for (i, path) in all.iter().enumerate() {
        for k in 0..2 {
            let mut bad = save.clone();
            let (last, way) = path.split_last().expect("a path");
            let mut m = &mut bad;
            for key in way {
                m = m
                    .get_mut(key.as_str())
                    .and_then(Value::as_object_mut)
                    .expect("an object");
            }
            m.insert(
                last.as_str(),
                nonsense[(i * 2 + k) % nonsense.len()].clone(),
            );
            // A value the file check refuses never gets here.
            let text = fio_json::dumps_compact(&Value::Object(bad));
            let Ok(bad) = doc::read_text("x", &text) else {
                continue;
            };
            play.session.restore_save(
                &mut play.world,
                doc::plan(bad, None, "", false).expect("full"),
            );
            play.script(400, 402);
        }
    }
    play.load(through_text(&save));
    assert_same(
        "a good save after the bad ones",
        &own("everything", save),
        &own("everything", play.full()),
    );

    // A save with nothing in it but its name changes nothing it can help.
    let empty = doc::read_text("x", r#"{"fio_savegame":true,"save_version":1}"#).expect("valid");
    play.load(empty);
    play.script(151, 200);
}

/// The weapon in hand and `gun2_obtained`: what version 2 kept.
#[test]
fn a_version_2_save_gives_back_the_weapons_it_kept() {
    let mut play = Play::everything();
    let v2 = r#"{"fio_savegame":true,"save_version":2,"player":{"pos":[1,40,2],"angle":0.5},"runtime":{"active_weapon":"gun1","gun2_obtained":true,"player_ammo":-4,"player_health":61}}"#;
    play.load(doc::read_text("x", v2).expect("valid"));
    let save = play.full();
    let shown = |key: &str| fio_json::dumps_compact(runtime(&save, key));
    assert_eq!(shown("weapons"), r#"["gun1","gun2"]"#);
    assert_eq!(shown("active_weapon"), r#""gun1""#);
    assert_eq!(
        (shown("player_ammo"), shown("player_health")),
        ("0".into(), "61".into())
    );
}

/// How long a save and a load hold the World, and how long the rest takes on
/// its own thread. `cargo test --release -p fio-diff --test savegame
/// how_long -- --ignored --nocapture`.
#[test]
#[ignore = "timing: run on its own, in release"]
fn how_long_a_save_holds_the_world() {
    use std::time::Instant;
    let ms = |t: Instant| t.elapsed().as_secs_f64() * 1000.0;
    let dir = std::env::temp_dir().join(format!("fio-save-time-{}", std::process::id()));
    for map in [
        "Office_1970s",
        "BigWorld_streaming_test",
        "Email_Terminals_Test",
    ] {
        let mut w = load_world(&root().join(format!("maps/{map}.json"))).expect("the map loads");
        let base = base_of(&w);
        let mut s = PlaySession::start(&mut w).expect("a player start");
        for t in 0..60 {
            tick(&mut s, &mut w, t);
        }
        let t = Instant::now();
        let full = s.capture_save(&w, map, AT);
        let capture = ms(t);
        let t = Instant::now();
        let save = doc::with_mode(full, "both", Some(&base));
        doc::write(dir.join("t.fiosave"), &save).unwrap();
        let write = ms(t);
        let t = Instant::now();
        let data = doc::read(dir.join("t.fiosave")).unwrap();
        let plan = doc::plan(data, Some(&base), map, false).unwrap();
        let read = ms(t);
        let t = Instant::now();
        s.restore_save(&mut w, plan);
        println!(
            "{map}: capture {capture:.1} ms, write {write:.1} ms (aside), read {read:.1} ms (aside), restore {:.1} ms",
            ms(t)
        );
    }
    let _ = std::fs::remove_dir_all(dir);
}

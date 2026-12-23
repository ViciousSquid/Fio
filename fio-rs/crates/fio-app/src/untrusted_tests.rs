//! Maps and games from strangers: what they name and run reaches no file but
//! the project's, changes nothing of the user's for good, and leaves the
//! user able to stop them.

use crate::loading::Source;
use crate::{headless_app, App};
use fio_editor::Editor;
use fio_sim::io_host::LevelChange;
use std::path::PathBuf;

const MAP: &str = r#"{"brushes": [{"id": "floor", "name": "floor", "pos": [0, -32, 0], "size": [2048, 64, 2048]}],
  "things": [{"type": "playerstart", "pos": [0, 40, 0], "properties": {"name": "start", "id": "s"}},
             {"type": "light", "pos": [0, 100, 0], "properties": {"name": "lamp", "id": "t-lamp"}}]}"#;

/// `<temp>/project` with a map open, and files of the user's beside it.
fn app(tag: &str) -> (App, PathBuf) {
    let dir = std::env::temp_dir().join(format!("fio-untrusted-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let root = dir.join("project");
    std::fs::create_dir_all(root.join("maps")).unwrap();
    std::fs::create_dir_all(root.join("cutscenes")).unwrap();
    std::fs::write(root.join("maps/one.json"), MAP).unwrap();
    std::fs::write(dir.join("mine.json"), MAP).unwrap();
    std::fs::write(dir.join("scene.json"), r#"{"camera": [], "name": "mine"}"#).unwrap();
    image::RgbaImage::from_pixel(8, 4, image::Rgba([9, 9, 9, 255])).save(dir.join("mine.png")).unwrap();
    let ed = Editor::open(root.join("maps/one.json"), fio_editor::default_registry(None), crate::new_context()).unwrap();
    (headless_app(ed, root), dir)
}

fn said(a: &App) -> String {
    a.ui.console.entries().iter().map(|e| e.plain()).collect::<Vec<_>>().join("\n")
}

/// What the map's logic, or a game's code, runs.
fn from_map(a: &mut App, lines: impl IntoIterator<Item = String>) {
    a.session.as_mut().unwrap().gameplay.state.console_commands.extend(lines);
    a.run_map_commands();
}

#[test]
fn a_level_changer_leads_to_no_file_outside_the_project() {
    let (mut a, dir) = app("level");
    let whole = dir.join("mine.json");
    let whole = whole.to_str().unwrap();
    a.toggle_play();
    for map in ["../mine.json", "maps/../../mine.json", whole, "\\\\server\\share\\mine.json", "//server/share/mine.json"] {
        let Source::File(p) = a.find_map(map) else { panic!("{map}") };
        assert!(!p.is_file(), "{map}");
        let change = LevelChange { target_map: Some(map.into()), destination_spawn: String::new(), generate: false, generator_params: None };
        a.follow_level_change(change);
        assert!(a.ed.path.as_ref().unwrap().ends_with("maps/one.json"), "{map}");
        assert!(a.session.is_some());
    }
    for map in ["../mine", "../../mine.json", whole, "\\\\server\\share\\mine"] {
        from_map(&mut a, [format!("map {map}")]);
        assert!(a.ed.path.as_ref().unwrap().ends_with("maps/one.json"), "{map}");
    }
    assert!(said(&a).contains("is outside the maps folder"), "{}", said(&a));
    // Naming one in the form does not read it either.
    assert!(fio_app::forms::start_names(&a.root, "../../mine.json").is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn pictures_and_cutscenes_come_from_the_project_and_the_console_says_so() {
    let (mut a, dir) = app("pictures");
    for name in ["../mine.png", dir.join("mine.png").to_str().unwrap(), "assets/../../mine.png"] {
        let mut assets = fio_sim::assets::Assets::new(&a.root);
        assert!(assets.bytes(name).is_none() && assets.stamp(name).is_none() && !assets.exists(name), "{name}");
        assert!(a.ui.assets.fresh_index(&a.root).bytes(name).is_none(), "{name}");
        let mut skies = fio_app::sky::Panoramas::default();
        skies.set_root(&a.root);
        skies.want(&[name]);
        while skies.loading() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            skies.want(&[name]);
        }
        assert!(skies.get(name).is_none(), "{name}");
    }
    a.drain_missing();
    assert!(said(&a).contains("'../mine.png' was not opened: a map may only use the files of its project"), "{}", said(&a));
    assert!(fio_sim::cutscene::cutscene_file_path(&a.root, "cutscenes/../../scene.json").is_none());
    a.load_cutscene("../scene.json");
    assert!(a.ui.cutscene.data.camera.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_maps_commands_leave_the_settings_as_they_are() {
    let (mut a, dir) = app("settings");
    a.toggle_play();
    let before = a.ui.settings.read_text();
    let numbers = |a: &App| (a.ui.settings.parallax, a.ui.settings.lod_bias);
    let had = numbers(&a);
    // Every command a map may run, with arguments that suit some of them.
    let mut lines = Vec::new();
    for c in fio_logic::commands::MAP_MAY {
        if matches!(*c, "map" | "load" | "loadgame" | "quickload" | "ql" | "save" | "savegame" | "quicksave" | "qs") {
            continue;
        }
        lines.extend(["", " 1", " 0.5", " off", " 3 3 3", " lamp", " lamp hidden true"].map(|v| format!("{c}{v}")));
    }
    for part in lines.chunks(20) {
        from_map(&mut a, part.iter().cloned());
        while !a.session.as_ref().unwrap().gameplay.state.console_commands.is_empty() {
            a.run_map_commands();
        }
    }
    assert_eq!(a.ui.settings.read_text(), before);
    assert_eq!(numbers(&a), had);
    // The user's own word is kept.
    a.console_submit("r_parallax 0.5");
    assert_ne!(a.ui.settings.read_text(), before);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn what_a_map_queued_ends_with_its_play() {
    let (mut a, dir) = app("ends");
    let authored = fio_json::dumps_compact(&a.ed.level_data());
    a.toggle_play();
    a.session.as_mut().unwrap().gameplay.state.console_commands.extend(["delete lamp".to_string(), "setprop start name x".into()]);
    a.toggle_play();
    a.run_map_commands();
    assert_eq!(fio_json::dumps_compact(&a.ed.level_data()), authored);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A flood of commands is run over several frames, in order, and none twice.
#[test]
fn a_flood_of_commands_leaves_the_user_their_frames() {
    let (mut a, dir) = app("flood");
    a.toggle_play();
    let (mut frames, mut longest) = (0, 0.0f64);
    a.session.as_mut().unwrap().gameplay.state.console_commands.extend((0..4000).map(|_| "clone lamp".to_string()));
    while !a.session.as_ref().unwrap().gameplay.state.console_commands.is_empty() {
        let t = std::time::Instant::now();
        a.run_map_commands();
        longest = longest.max(t.elapsed().as_secs_f64());
        frames += 1;
    }
    assert_eq!(a.ed.world.things.len(), 4002);
    assert!(frames > 1 && longest < 1.0, "{frames} frames, the longest {longest} s");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A map's slots are plain files of its own, few of them waiting.
#[test]
fn a_maps_saves_are_plain_files_and_do_not_pile_up() {
    let (mut a, dir) = app("saves");
    a.toggle_play();
    from_map(&mut a, ["save a:b".to_string(), "save CON".into(), "save ../../x?y".into()]);
    a.poll_saves(true);
    let mut names: Vec<_> = std::fs::read_dir(a.root.join("saves")).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    names.sort();
    assert_eq!(names, ["map-one-CON.fiosave", "map-one-a_b.fiosave", "map-one-x_y.fiosave"]);
    for _ in 0..200 {
        a.console_command("save again", true);
    }
    assert!(a.saves.waiting() <= 32);
    a.poll_saves(true);
    assert!(!dir.join("x").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// (The fault is none a map can cause: the bodies are spoilt by hand.)
#[test]
fn a_fault_in_play_ends_the_play_and_the_users_map_is_back() {
    for command in [true, false] {
        let (_, dir) = app("fault");
        let root = dir.join("project");
        let drum = r#"{"type": "prop_physics", "pos": [0, 200, 90], "properties": {"name": "drum", "id": "t-drum", "render_mode": "model", "model_path": "assets/models/Oil_Drum.obj", "physics_enabled": true, "no_collision": false, "mass": 20.0, "gravity": true}}, "#;
        std::fs::write(root.join("maps/two.json"), MAP.replace(r#"{"type": "light""#, &format!(r#"{drum}{{"type": "light""#))).unwrap();
        let ed = Editor::open(root.join("maps/two.json"), fio_editor::default_registry(None), crate::new_context()).unwrap();
        let mut a = headless_app(ed, root);
        let lamp = |a: &App| a.ed.world.things.props.iter().find(|p| p.get("name").and_then(|n| n.as_str()) == Some("lamp")).map(fio_json::Map::len);
        let authored = lamp(&a);
        assert!(authored.is_some());
        a.toggle_play();
        a.play_frame(1.0 / 30.0);
        let s = a.session.as_mut().unwrap();
        assert!(!s.props.soma.tier.is_empty());
        if !command {
            s.props.soma.mass.clear();
            s.props.soma.tier.clear();
            s.props.soma.friction.clear();
            s.props.soma.solid.clear();
        }
        if command {
            a.play_failed("the map's command 'x'", &"why");
        } else {
            for _ in 0..3 {
                a.play_frame(1.0 / 30.0);
            }
        }
        assert!(!a.playing(), "{command}");
        assert!(said(&a).contains("Play stopped: "), "{}", said(&a));
        assert_eq!(lamp(&a), authored);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// Every command, property and input a map may use, with values no map
/// should have, on maps of every kind of thing: nothing panics.
fn fuzz(maps: &[&str], rounds: usize, seed: u64) -> std::collections::BTreeMap<String, String> {
    use std::sync::{Arc, Mutex};
    let mut rng = seed;
    let mut any = move |n: usize| {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        (rng % n as u64) as usize
    };
    let project = fio_sim::assets::default_project_root();
    let mut faults = std::collections::BTreeMap::new();
    let at = Arc::new(Mutex::new(String::new()));
    let hook = std::panic::take_hook();
    let seen = at.clone();
    std::panic::set_hook(Box::new(move |i| *seen.lock().unwrap() = i.to_string().replace('\n', " ")));
    const ODD: [&str; 36] = [
        "", "0", "-1", "1", "nan", "inf", "-inf", "1e308", "-1e308", "1e-320", "9223372036854775807", "-9223372036854775808", "1e39",
        "2147483648", "4294967296", "true", "false", "[]", "{}", "null", "[1]", "[1,2,3]", "[nan,nan,nan]", "[1e308,1e308,1e308]", "[-1,-1,-1]",
        "0 0 0", "1e300 1e300 1e300", "nan nan nan", "\u{0}", "é漢🙂", "../../x.png", "\"", "x=y", "!player", "[[[[]]]]", "0.0000001",
    ];
    for name in maps {
        let doc = fio_json::parse_bytes(&std::fs::read(project.join("maps").join(name)).unwrap()).unwrap();
        let fresh = || {
            let ed = Editor::load_doc(&doc, fio_editor::default_registry(Some(&project)), fio_entities::EntityContext::deterministic(), || "2026-01-01T00:00:00".into()).unwrap();
            let mut a = headless_app(ed, project.clone());
            a.toggle_play();
            a
        };
        let mut a = fresh();
        if a.session.is_none() {
            continue;
        }
        let registry = crate::props_ui::io_registry();
        for _ in 0..rounds {
            let w = &a.ed.world;
            let (b, t) = (w.brushes.len(), w.things.len());
            let n = any(b + t);
            let (record, id) = if n < b { (&w.brushes.records[n], w.brushes.ids[n].to_string()) } else { (&w.things.props[n - b], w.things.ids[n - b].to_string()) };
            let keys: Vec<String> = record.keys().map(|k| k.to_string()).collect();
            let kind = if n < b { "door".to_string() } else { w.things.kind[n - b].to_string() };
            let odd = ODD[any(ODD.len())];
            let line = match any(4) {
                0 | 1 if !keys.is_empty() => format!("setprop {id} {} {odd}", keys[any(keys.len())]),
                2 => {
                    let inputs = registry.get_input_names(&kind);
                    if inputs.is_empty() { continue }
                    format!("fire {id} {} {odd}", inputs[any(inputs.len())])
                }
                _ => {
                    let c = fio_logic::commands::MAP_MAY[any(fio_logic::commands::MAP_MAY.len())];
                    if ["map", "load", "save", "quick", "q", "each"].iter().any(|p| c.starts_with(p)) {
                        continue;
                    }
                    match any(3) {
                        0 => format!("{c} {odd}"),
                        1 => format!("{c} {id} {odd}"),
                        _ => format!("{c} {id} {odd} {}", ODD[any(ODD.len())]),
                    }
                }
            };
            let bad = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                a.console_command(&line, true);
                a.play_frame(1.0 / 60.0);
            }))
            .is_err();
            let ended = a.session.is_none();
            if bad || ended {
                let why = at.lock().unwrap().clone();
                if !why.is_empty() {
                    faults.entry(why.split(" at ").nth(1).unwrap_or(&why).chars().take(160).collect()).or_insert(format!("{name}: {line}"));
                }
                at.lock().unwrap().clear();
                a = fresh();
            }
        }
    }
    std::panic::set_hook(hook);
    faults
}

#[test]
#[ignore = "long: FIO_FUZZ=rounds"]
fn odd_values_on_shipped_maps_for_long() {
    let rounds = std::env::var("FIO_FUZZ").ok().and_then(|v| v.parse().ok()).unwrap_or(2_000);
    let seed = std::env::var("FIO_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let maps = ["Simple_Map_Test.json", "Key_Test.json", "Glass_Test.json", "Spawner_Test.json", "Speaker_Test.json", "Portal_Test.json", "Elevator_Test.json", "Email_Terminals_Test.json", "Light_Test.json", "Fog_Test.json", "MonsterTest.json", "Terrain_Test_small.json"];
    let faults = fuzz(&maps, rounds, seed);
    for (at, how) in &faults {
        println!("FAULT {at}\n   {how}");
    }
    assert!(faults.is_empty());
}

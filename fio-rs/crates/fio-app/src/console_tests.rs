//! The console's commands, run as typed into a window-less app: what they
//! log (Python's text, `editor/console_commands.py`), what they change, and
//! that each change while editing is one undo step.

use crate::{headless_app, App};
use fio_app::console::Entry;
use fio_editor::{Command, Editor};
use fio_json::Value;
use fio_world::ObjectRef;
use std::path::PathBuf;

const MAP: &str = r#"{
  "brushes": [
    {"id": "b-wall", "name": "wall", "pos": [0, 0, 0], "size": [64, 64, 64]},
    {"id": "b-door", "name": "door1", "pos": [200, 0, 0], "size": [64, 128, 16], "is_door": true},
    {"id": "b-trig", "name": "pad", "pos": [400, 0, 0], "size": [64, 64, 64], "is_trigger": true}
  ],
  "things": [
    {"type": "playerstart", "pos": [0, 100, 300], "properties": {"name": "start", "id": "t-start"}},
    {"type": "light", "pos": [0, 100, 0], "properties": {"name": "lamp", "id": "t-lamp", "intensity": 1.0}},
    {"type": "light", "pos": [0, 100, 50], "properties": {"name": "lamp2", "id": "t-lamp2"}},
    {"type": "portal", "pos": [10, 20, 30], "properties": {"name": "A", "id": "t-a", "portal_target": "B", "active": true, "color": [1, 2, 3]}},
    {"type": "portal", "pos": [40, 20, 30], "properties": {"name": "B", "id": "t-b", "portal_target": "A", "active": true}},
    {"type": "portal", "pos": [80, 20, 30], "properties": {"name": "C", "id": "t-c", "active": false}}
  ]
}"#;

fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fio-console-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn app(tag: &str) -> App {
    let doc = fio_json::parse(MAP).unwrap();
    let root = fio_sim::assets::default_project_root();
    let ed = Editor::load_doc(
        &doc,
        fio_editor::default_registry(Some(&root)),
        fio_entities::EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap();
    headless_app(ed, temp_root(tag))
}

/// Type `line`; what it logged, as the console shows each message.
fn run(app: &mut App, line: &str) -> Vec<String> {
    let before = app.ui.console.entries().len();
    app.console_submit(line);
    app.ui.console.entries().iter().skip(before).filter(|e| !matches!(e, Entry::Echo(_))).map(Entry::plain).collect()
}

fn level(app: &App) -> String {
    fio_json::dumps_compact(&app.ed.level_data())
}

fn thing(app: &App, name: &str) -> ObjectRef {
    fio_app::console::find_by_name(&app.ed.world, name).unwrap_or_else(|| panic!("no '{name}'"))
}

fn props<'a>(app: &'a App, name: &str) -> &'a fio_json::Map {
    app.record_of(thing(app, name)).unwrap()
}

fn undo(app: &mut App) {
    app.edit_now(Command::Undo);
}

#[test]
fn outputs_and_inputs_list_the_types_names() {
    let mut a = app("names");
    let reg = crate::props_ui::io_registry();
    assert_eq!(run(&mut a, "outputs door1"), [format!("[Info] Outputs for door1: {}", reg.get_output_names("door").join(", "))]);
    let inputs = run(&mut a, "inputs door1");
    assert!(inputs[0].starts_with("[Info] Inputs for door1: Open, Close, Toggle, Stop, Reverse, Lock, Unlock"), "{inputs:?}");
    assert_eq!(run(&mut a, "inputs pad"), [format!("[Info] Inputs for pad: {}", reg.get_input_names("trigger").join(", "))]);
    assert_eq!(run(&mut a, "outputs lamp"), [format!("[Info] Outputs for lamp: {}", reg.get_output_names("light").join(", "))]);
    assert_eq!(run(&mut a, "outputs"), ["[Error] Usage: outputs <entity>"]);
    assert_eq!(run(&mut a, "inputs nobody"), ["[Error] Entity 'nobody' not found"]);
}

#[test]
fn connect_aims_by_uuid_is_one_undo_step_and_disconnect_filters() {
    let mut a = app("connect");
    let before = level(&a);
    assert_eq!(run(&mut a, "connect pad OnTrigger"), ["[Error] Usage: connect <source> <o> <target> <input> [delay] [param]"]);
    assert_eq!(run(&mut a, "connect pad OnTrigger lamp TurnOff soon"), ["[Error] Invalid delay 'soon' (must be a number)"]);
    assert_eq!(run(&mut a, "connect nobody OnTrigger lamp TurnOff"), ["[Error] Source 'nobody' not found"]);
    assert_eq!(
        run(&mut a, "connect pad OnTrigger lamp TurnOff 0.5 red  alert"),
        ["[Info] Connected pad.OnTrigger → lamp.TurnOff (delay=0.5) param='red alert'"]
    );
    let conns = a.connection_records(thing(&a, "pad"));
    let want = fio_json::parse(
        r#"{"output": "OnTrigger", "target": "lamp", "input": "TurnOff", "parameter": "red alert", "delay": 0.5, "fire_once": false, "target_id": "t-lamp"}"#,
    )
    .unwrap();
    assert_eq!(conns, [want]);
    // A target not (yet) there: said, and linked by name alone.
    assert_eq!(
        run(&mut a, "connect lamp OnTurnedOn ghost Show"),
        ["[Warning] Target 'ghost' not found (connection will still be created)", "[Info] Connected lamp.OnTurnedOn → ghost.Show"]
    );
    assert!(a.connection_records(thing(&a, "lamp"))[0].get("target_id").is_none());
    assert_eq!(
        run(&mut a, "connect pad OnTrigger door1 Open 2"),
        ["[Info] Connected pad.OnTrigger → door1.Open (delay=2.0)"]
    );
    assert_eq!(
        run(&mut a, "connections"),
        [
            "[Info] === ALL I/O CONNECTIONS ===",
            "[Info] pad.OnTrigger → lamp.TurnOff",
            "[Info] pad.OnTrigger → door1.Open",
            "[Info] lamp.OnTurnedOn → ghost.Show",
            "[Info] Total connections: 3",
        ]
    );
    assert_eq!(run(&mut a, "disconnect pad ontrigger DOOR1"), ["[Info] Removed 1 connection(s) from 'pad'"]);
    assert_eq!(run(&mut a, "disconnect pad OnStartTouch"), ["[Warning] No matching connections on 'pad'"]);
    assert_eq!(run(&mut a, "disconnect wall"), ["[Info] 'wall' has no I/O connections"]);
    assert_eq!(run(&mut a, "disconnect"), ["[Error] Usage: disconnect <source> [output] [target] [input]"]);
    assert_eq!(run(&mut a, "disconnect lamp"), ["[Info] Removed 1 connection(s) from 'lamp'"]);
    // Five steps: three connects, two disconnects.
    for _ in 0..5 {
        undo(&mut a);
    }
    assert_eq!(level(&a), before);
}

#[test]
fn spawn_adds_named_entities_one_step_each() {
    let mut a = app("spawn");
    let before = level(&a);
    let things = a.ed.world.things.len();
    assert_eq!(
        run(&mut a, "spawn"),
        ["[Error] Usage: spawn prop health 25   or   spawn light   or   spawn playerstart [name]"]
    );
    assert_eq!(run(&mut a, "spawn light"), ["[Info] Spawned light at [0, 100, 0] named 'Light_1'"]);
    assert_eq!(props(&a, "Light_1").get("type"), Some(&Value::Str("light".into())));
    assert_eq!(
        run(&mut a, "spawn prop health 50"),
        ["[Info] Spawned Prop collection: health (value=50) named 'Prop_health_2'"]
    );
    let p = props(&a, "Prop_health_2");
    // A collectible is a prop_physics (`Prop.__new__`), still, no collision.
    assert_eq!(p.get("type"), Some(&Value::Str("prop_physics".into())));
    // Typed as text, saved as Python's `to_dict` heals it (an int).
    assert_eq!(p.get("collect_value"), Some(&Value::Int(50)));
    assert_eq!(p.get("sprite_path"), Some(&Value::Str("assets/sprites/health.png".into())));
    assert_eq!(p.get("no_collision"), Some(&Value::Bool(true)));
    run(&mut a, "spawn prop gun2");
    let g = props(&a, "Prop_gun2_3");
    assert_eq!((g.get("collect_type"), g.get("collect_item")), (Some(&Value::Str("item".into())), Some(&Value::Str("gun2".into()))));
    assert_eq!(g.get("sprite_path"), Some(&Value::Str("assets/sprites/gun2.png".into())));
    run(&mut a, "spawn prop key");
    assert_eq!(props(&a, "Prop_key_4").get("sprite_path"), Some(&Value::Str("assets/sprites/bluekey.png".into())));
    assert_eq!(run(&mut a, "spawn prop"), ["[Error] Usage: spawn prop <health|ammo|gun1|gun2|gun3|custom1|custom2|key> [value]"]);
    assert_eq!(run(&mut a, "spawn levelchanger"), ["[Info] Spawned LevelChanger at [0, 40, 0] named 'LevelChanger_6'"]);
    assert_eq!(props(&a, "LevelChanger_6").get("target_map"), Some(&Value::Str("Simple_Map_Test.json".into())));
    assert_eq!(run(&mut a, "spawn tree"), ["[Error] Unknown spawn type 'tree'. Try: prop, light, levelchanger or playerstart"]);
    // A PlayerStart stands on the floor ahead of the camera, selected.
    let shown = run(&mut a, "spawn playerstart second");
    assert!(shown[0].starts_with("[Info] Spawned PlayerStart 'second' at ["), "{shown:?}");
    // The camera at (0, 150, 400) faces -Z: 160 ahead, nothing below, so
    // the feet stay at its height and the hull's centre is 50 above.
    assert!(shown[0].ends_with(", 200.0, 240.0] (feet at 150.0)"), "{shown:?}");
    assert_eq!(a.ed.selection, [thing(&a, "second")]);
    assert_eq!(a.ed.world.things.len(), things + 6);
    for _ in 0..6 {
        undo(&mut a);
    }
    assert_eq!(level(&a), before);
}

#[test]
fn delete_removes_one_by_name_or_all_of_a_type_after_asking() {
    let mut a = app("delete");
    let before = level(&a);
    assert_eq!(run(&mut a, "delete"), ["[Error] Usage: delete <entity_name>  or  delete all <type>"]);
    assert_eq!(run(&mut a, "kill nobody"), ["[Error] Entity 'nobody' not found"]);
    assert_eq!(run(&mut a, "delete lamp2"), ["[Info] Deleted entity: lamp2"]);
    assert!(fio_app::console::find_by_name(&a.ed.world, "lamp2").is_none());
    undo(&mut a);
    assert_eq!(level(&a), before);
    assert_eq!(run(&mut a, "delete all monster"), ["[Info] No entities of type 'monster' found"]);
    // Asked first; nothing goes until the answer.
    assert!(run(&mut a, "delete all Light").is_empty());
    let crate::ui::Dialog::DeleteAll { objects, type_name, question } = std::mem::replace(&mut a.ui.dialog, crate::ui::Dialog::None)
    else {
        panic!("no question")
    };
    assert_eq!(question, "2 Light entities will be deleted.\n\nAre you sure?");
    a.delete_all_answered(objects.clone(), &type_name, false);
    assert_eq!(a.ui.console.entries().back().unwrap().plain(), "[Info] Delete cancelled");
    assert_eq!(level(&a), before);
    a.delete_all_answered(objects, &type_name, true);
    assert_eq!(a.ui.console.entries().back().unwrap().plain(), "[Info] Deleted 2 Light entity(s)");
    assert_eq!(a.ed.world.things.len(), 4);
    undo(&mut a);
    assert_eq!(level(&a), before);
    // A brush's kind counts, as does a door's display name.
    run(&mut a, "delete all door");
    let crate::ui::Dialog::DeleteAll { question, .. } = &a.ui.dialog else { panic!() };
    assert_eq!(question, "1 Door entity will be deleted.\n\nAre you sure?");
}

#[test]
fn tint_sets_and_clears_as_undoable_edits() {
    let mut a = app("tint");
    let before = level(&a);
    assert_eq!(run(&mut a, "tint wall"), ["[Error] Usage: tint <name> <R> <G> <B>  or  tint <name> clear"]);
    assert_eq!(run(&mut a, "tint wall 1 2"), ["[Error] Usage: tint <name> <R> <G> <B>  (values 0-255)"]);
    assert_eq!(run(&mut a, "tint wall 1 x 2"), ["[Error] R, G, B must be integers 0-255"]);
    assert_eq!(run(&mut a, "tint wall 300 -4 7"), ["[Info] Set tint on 'wall' to (255, 0, 7)"]);
    assert_eq!(props(&a, "wall").get("tint"), Some(&fio_json::parse("[255, 0, 7]").unwrap()));
    assert_eq!(run(&mut a, "tint lamp 9 9 9"), ["[Info] Set tint on 'lamp' to (9, 9, 9)"]);
    assert_eq!(run(&mut a, "tint wall CLEAR"), ["[Info] Cleared tint on 'wall'"]);
    assert!(props(&a, "wall").get("tint").is_none());
    for _ in 0..3 {
        undo(&mut a);
    }
    assert_eq!(level(&a), before);
}

#[test]
fn portal_commands_keep_linked_portals_in_one_state() {
    let mut a = app("portals");
    let before = level(&a);
    assert_eq!(
        run(&mut a, "portal_list"),
        [
            "[Info] === PORTALS (3) ===",
            "[Info]   'A' → 'B' [ACTIVE] at (10, 20, 30) color=(1, 2, 3)",
            "[Info]   'B' → 'A' [ACTIVE] at (40, 20, 30) color=(255, 255, 255)",
            "[Info]   'C' → '' [inactive] at (80, 20, 30) color=(255, 255, 255)",
        ]
    );
    // Linking C to A brings A and B to C's state (inactive).
    assert_eq!(run(&mut a, "portal_link C A"), ["[Info] Portal 'C' linked to 'A'"]);
    for n in ["A", "B", "C"] {
        assert_eq!(props(&a, n).get("active"), Some(&Value::Bool(false)), "{n}");
    }
    assert_eq!(run(&mut a, "portal_enable B"), ["[Info] Portal 'B' enabled"]);
    for n in ["A", "B", "C"] {
        assert_eq!(props(&a, n).get("active"), Some(&Value::Bool(true)), "{n}");
    }
    assert_eq!(run(&mut a, "portal_disable nobody"), ["[Error] Portal 'nobody' not found"]);
    assert_eq!(run(&mut a, "portal_link A Z"), ["[Info] Portal 'A' linked to 'Z' (target does not exist yet)"]);
    assert_eq!(run(&mut a, "portal_color B 0 128 999"), ["[Info] Portal 'B' color set to (0, 128, 255)"]);
    assert_eq!(run(&mut a, "portal_color lamp 1 1 1"), ["[Error] Portal 'lamp' not found"]);
    assert_eq!(
        run(&mut a, "portal_create P Q 100 0 -50"),
        ["[Info] Created portal pair: 'P' ↔ 'Q' at (100, 0, -50)"]
    );
    let ObjectRef::Thing(p) = thing(&a, "P") else { panic!() };
    assert_eq!(a.ed.world.things.pos[a.ed.world.things.row(p).unwrap()].x, 36.0);
    assert_eq!(props(&a, "Q").get("portal_target"), Some(&Value::Str("P".into())));
    assert_eq!(run(&mut a, "portal_delete P and_pair"), ["[Info] Deleted portal(s): P, Q"]);
    assert_eq!(run(&mut a, "portal_create"), [
        "[Error] Usage: portal_create <name1> <name2> [x y z]",
        "[Info]   Creates two linked portals. Optional position defaults to camera/PlayerStart",
    ]);
    // link, enable, link, color, create, delete.
    for _ in 0..6 {
        undo(&mut a);
    }
    assert_eq!(level(&a), before);
}

#[test]
fn view_distance_and_fog_commands_say_what_python_says() {
    let mut a = app("fog");
    assert_eq!(
        run(&mut a, "r_viewdistance"),
        ["[Info] View distance: 4096 units", "[Info] Fog: 2458 → 3768 (opaque), clip at 4096"]
    );
    assert_eq!(
        run(&mut a, "farplane 100"),
        ["[Warning] View distance clamped to 500 units.", "[Info] Fog: 300 → 460 (opaque), clip at 500"]
    );
    assert_eq!(run(&mut a, "viewdistance 8000"), ["[Info] View distance: 8000 units", "[Info] Fog: 4800 → 7360 (opaque), clip at 8000"]);
    assert_eq!(run(&mut a, "r_viewdistance far"), ["[Error] Usage: r_viewdistance <units>"]);
    assert_eq!(
        run(&mut a, "fogend 9000"),
        [
            "[Warning] Fog end pulled back to 7840: it must go opaque before the 8000 clip, or geometry pops.",
            "[Info] Fog: 4800 → 7840 (opaque), clip at 8000",
        ]
    );
    assert_eq!(run(&mut a, "r_fogstart 1000"), ["[Info] Fog: 1000 → 7840 (opaque), clip at 8000"]);
    assert_eq!(run(&mut a, "fogdist 2000 3000"), ["[Info] Fog: 2000 → 3000 (opaque), clip at 8000"]);
    assert_eq!(
        run(&mut a, "r_fogdistance auto"),
        ["[Info] Fog distance tracking the view distance again.", "[Info] Fog: 4800 → 7360 (opaque), clip at 8000"]
    );
    assert_eq!(run(&mut a, "fogdensity"), ["[Info] Fog density: 0.0000  (linear ramp)"]);
    assert_eq!(run(&mut a, "fogdensity 0.002"), ["[Info] Fog density: 0.0020"]);
    assert_eq!(run(&mut a, "r_fogcolor"), ["[Info] Fog color: [0.10, 0.10, 0.15]"]);
    assert_eq!(
        run(&mut a, "r_clearcolor 255 128 0"),
        ["[Info] Fog color: [1.00, 0.50, 0.00] (also the background past the far plane)"]
    );
    assert_eq!(run(&mut a, "fogcolour 1 2"), ["[Error] Usage: r_fogcolor <r> <g> <b>   (0-255 or 0.0-1.0)"]);
    assert_eq!(run(&mut a, "ambient 51"), ["[Info] Ambient light: [0.20, 0.20, 0.20]"]);
    assert_eq!(run(&mut a, "r_ambient 0.1 0.2 0.3"), ["[Info] Ambient light: [0.10, 0.20, 0.30]"]);
    assert_eq!(run(&mut a, "ambient 0.1 0.2"), ["[Error] Usage: ambient <level> | <r> <g> <b> | off"]);
    assert_eq!(run(&mut a, "ambient off"), ["[Info] Ambient light: [0.00, 0.00, 0.00]"]);
    assert_eq!(
        run(&mut a, "distancefog off"),
        ["[Info] Distance fog: OFF", "[Warning] With fog off, geometry will pop at the far plane (8000 units)."]
    );
    assert_eq!(run(&mut a, "r_distancefog"), ["[Info] Distance fog: ON"]);
    // What the renderer is handed.
    let u = a.ui.view_distance.uniform();
    assert_eq!((u.far, u.fog), (8000.0, [4800.0, 7360.0, 0.002, 1.0]));
    assert_eq!(u.color, [1.0, 128.0 / 255.0, 0.0].map(|c: f64| c as f32));
    assert_eq!(
        run(&mut a, "r_list"),
        ["[Info] === Current Render Settings ===\n\nRenderer: Classic\nDisplay: Textured\nShadows: OFF\nWater quality cap: per brush\n--- View Distance & Fog ---\nView Distance: 8000\nDistance Fog: ON\nVolumetric Fog: OFF\nFog Start: 4800 (auto)\nFog End: 7360 (auto)\nFog Density: 0.0020\nFog Color: [1.00, 0.50, 0.00]\nAmbient Light: [0.00, 0.00, 0.00]"]
    );
}

#[test]
fn volumetric_fog_is_off_by_default_and_the_command_switches_it() {
    let mut a = app("volfog");
    assert!(!a.ui.view_distance.volumetric, "off unless asked for");
    assert_eq!(run(&mut a, "r_fogvolumetric on"), ["[Info] Volumetric fog: ON"]);
    assert!(a.ui.view_distance.volumetric);
    // Its state is in the settings list, beside the other fog settings.
    let rows = a.ui.view_distance.describe();
    assert!(rows.iter().any(|(k, v)| *k == "Volumetric Fog" && v == "ON"), "{rows:?}");
    assert_eq!(run(&mut a, "fogvolumetric off"), ["[Info] Volumetric fog: OFF"]);
    assert!(!a.ui.view_distance.volumetric);
    // No argument toggles, as `r_distancefog`.
    assert_eq!(run(&mut a, "r_fogvolumetric"), ["[Info] Volumetric fog: ON"]);
    assert_eq!(run(&mut a, "r_fogvolumetric"), ["[Info] Volumetric fog: OFF"]);
    assert_eq!(run(&mut a, "r_fogvolumetric 1"), ["[Info] Volumetric fog: ON"]);
    // The distance fog is untouched by it, and the renderer's uniform too.
    let u_on = a.ui.view_distance.uniform();
    run(&mut a, "r_fogvolumetric 0");
    let u_off = a.ui.view_distance.uniform();
    assert_eq!((u_on.far, u_on.fog, u_on.color), (u_off.far, u_off.fog, u_off.color));
    assert!(a.ui.view_distance.fog_enabled);
}

#[test]
fn saves_lists_the_save_files_with_their_map() {
    let mut a = app("saves");
    assert_eq!(run(&mut a, "saves"), ["[Info] No saved games found."]);
    let dir = a.root.join("saves");
    std::fs::write(dir.join("b.fiosave"), r#"{"map": "maps/Key_Test.json", "saved_at": "2026-12-01T10:00:00"}"#).unwrap();
    std::fs::write(dir.join("a.FIOSAVE"), "not json").unwrap();
    std::fs::write(dir.join("notes.txt"), "x").unwrap();
    assert_eq!(
        run(&mut a, "listsaves"),
        [
            "[Info] === SAVES (2) ===",
            "[Info]   a.FIOSAVE",
            "[Info]   b.fiosave  [map: maps/Key_Test.json, saved: 2026-12-01T10:00:00]",
        ]
    );
}

#[test]
fn play_commands_noclip_physics_and_edits_stop_puts_back() {
    let mut a = app("play");
    assert_eq!(run(&mut a, "noclip"), ["[Error] Command 'noclip' can only be used in Play Mode."]);
    assert_eq!(run(&mut a, "physics off"), ["[Error] Command 'physics' can only be used in Play Mode."]);
    let before = level(&a);
    a.toggle_play();
    assert!(a.session.is_some(), "the map has a PlayerStart");
    assert_eq!(run(&mut a, "noclip"), ["[Info] Noclip set to OFF"]);
    assert!(!a.session.as_ref().unwrap().player.physics_enabled);
    assert_eq!(run(&mut a, "physics on"), ["[Info] Physics set to ON"]);
    assert_eq!(run(&mut a, "physics"), ["[Info] Physics set to OFF"]);
    assert!(!a.session.as_ref().unwrap().player.physics_enabled);
    // Map-changing commands wait for the editor.
    assert_eq!(
        run(&mut a, "spawn light"),
        ["[Warning] 'spawn' changes the map: stop Play first (in Play it is not in this version of Fio yet)"]
    );
    assert_eq!(run(&mut a, "spawn playerstart"), ["[Error] A PlayerStart is placed in the editor: stop Play first"]);
    // Property writes in Play go to the running World and come back at Stop.
    assert_eq!(run(&mut a, "tint lamp 1 2 3"), ["[Info] Set tint on 'lamp' to (1, 2, 3)"]);
    assert_eq!(run(&mut a, "set lamp intensity 7"), ["[Info] Set lamp.intensity = 7"]);
    assert_eq!(run(&mut a, "portal_disable A"), ["[Info] Portal 'A' disabled"]);
    assert_eq!(props(&a, "B").get("active"), Some(&Value::Bool(false)));
    a.toggle_play();
    assert_eq!(level(&a), before, "Stop restores what the console wrote in Play");
    assert!(a.ed.history.undo_label().is_none(), "nothing written in Play is an undo step");
}

/// The owner's two Advanced knobs (Rust additions, no Python oracle):
/// `r_parallax` and `r_lodbias` (also `image_lodBias`, in any case) print,
/// set, refuse what is not a number, clamp, and are saved to settings.
#[test]
fn parallax_and_lod_bias_set_clamp_and_save() {
    let mut a = app("knobs");
    a.renderer = fio_app::renderers::Renderer::Advanced;
    assert_eq!(run(&mut a, "r_parallax"), ["[Info] Parallax scale: 1"]);
    assert_eq!(run(&mut a, "r_parallax 2"), ["[Info] Parallax scale: 2"]);
    assert_eq!(a.ui.settings.parallax, 2.0);
    assert_eq!(run(&mut a, "r_parallax 0"), ["[Info] Parallax scale: off"]);
    assert_eq!(run(&mut a, "r_parallax 0.5"), ["[Info] Parallax scale: 0.5"]);
    assert_eq!(run(&mut a, "r_parallax -1"), ["[Error] Parallax scale cannot be negative (0 turns it off)."]);
    assert_eq!(run(&mut a, "r_parallax deep"), ["[Error] Usage: r_parallax <scale>   (0 = off, 1 = default, at most 4)"]);
    assert_eq!(run(&mut a, "r_parallax inf"), ["[Error] Usage: r_parallax <scale>   (0 = off, 1 = default, at most 4)"]);
    assert_eq!(run(&mut a, "r_parallax 9"), ["[Warning] Parallax scale clamped to 4.", "[Info] Parallax scale: 4"]);
    assert_eq!(a.ui.settings.parallax, 4.0);
    assert_eq!(run(&mut a, "r_lodbias"), ["[Info] Texture LOD bias: 0"]);
    assert_eq!(run(&mut a, "r_lodbias -3"), ["[Info] Texture LOD bias: -3"]);
    assert_eq!(run(&mut a, "image_lodBias 2.5"), ["[Info] Texture LOD bias: 2.5"]);
    assert_eq!(run(&mut a, "IMAGE_LODBIAS -40"), ["[Warning] Texture LOD bias clamped to -16.", "[Info] Texture LOD bias: -16"]);
    assert_eq!(run(&mut a, "image_lodbias nan"), ["[Error] Usage: image_lodbias <bias>   (negative sharper, positive blurrier, -16..16)"]);
    assert_eq!(a.ui.settings.lod_bias, -16.0);
    // Saved, and read back by a fresh load of the settings.
    let text = a.ui.settings.read_text();
    assert_eq!(fio_app::hd_material::parallax_from_settings(&text), 4.0);
    assert_eq!(fio_app::hd_material::lod_bias_from_settings(&text), -16.0);
    // In Classic it still sets, and says it is for Advanced.
    a.renderer = fio_app::renderers::Renderer::Classic;
    assert_eq!(run(&mut a, "r_parallax 1"), ["[Info] Parallax scale: 1 (Advanced only; the renderer is Classic)"]);
    assert!(run(&mut a, "help")[0].lines().any(|l| l.starts_with("r_lodbias / image_lodbias ")));
}

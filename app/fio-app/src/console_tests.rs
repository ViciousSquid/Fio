//! The console's commands, run as typed into a window-less app: what they
//! log (Python's text, `editor/console_commands.py`), what they change, and
//! that each change while editing is one undo step.

use crate::{headless_app, App};
use fio_app::console::{find_object, Entry};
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
    {"type": "playerstart", "pos": [0, 100, 300], "properties": {"type": "playerstart", "name": "start", "id": "t-start"}},
    {"type": "light", "pos": [0, 100, 0], "properties": {"name": "lamp", "id": "t-lamp", "intensity": 1.0}},
    {"type": "light", "pos": [0, 100, 50], "properties": {"name": "lamp2", "id": "t-lamp2"}},
    {"type": "portal", "pos": [10, 20, 30], "properties": {"name": "A", "id": "t-a", "portal_target": "B", "active": true, "color": [1, 2, 3]}},
    {"type": "portal", "pos": [40, 20, 30], "properties": {"name": "B", "id": "t-b", "portal_target": "A", "active": true}},
    {"type": "portal", "pos": [80, 20, 30], "properties": {"name": "C", "id": "t-c", "active": false}}
  ]
}"#;

pub(crate) fn temp_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fio-console-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub(crate) fn app(tag: &str) -> App {
    app_with(tag, "")
}

/// The map with `more` things at its end.
pub(crate) fn app_with(tag: &str, more: &str) -> App {
    let doc = fio_json::parse(&MAP.replace("\n  ]\n}", &format!("{more}\n  ]\n}}"))).unwrap();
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
pub(crate) fn run(app: &mut App, line: &str) -> Vec<String> {
    let before = app.ui.console.entries().len();
    app.console_submit(line);
    app.ui
        .console
        .entries()
        .iter()
        .skip(before)
        .filter(|e| !matches!(e, Entry::Echo(_)))
        .map(Entry::plain)
        .collect()
}

pub(crate) fn level(app: &App) -> String {
    fio_json::dumps_compact(&app.ed.level_data())
}

pub(crate) fn thing(app: &App, name: &str) -> ObjectRef {
    fio_app::console::find_by_name(&app.ed.world, name).unwrap_or_else(|| panic!("no '{name}'"))
}

pub(crate) fn props<'a>(app: &'a App, name: &str) -> &'a fio_json::Map {
    app.record_of(thing(app, name)).unwrap()
}

pub(crate) fn undo(app: &mut App) {
    app.edit_now(Command::Undo);
}

#[test]
fn outputs_and_inputs_list_the_types_names() {
    let mut a = app("names");
    let reg = crate::props_ui::io_registry();
    assert_eq!(
        run(&mut a, "outputs door1"),
        [format!(
            "[Info] Outputs for door1: {}",
            reg.get_output_names("door").join(", ")
        )]
    );
    let inputs = run(&mut a, "inputs door1");
    assert!(
        inputs[0].starts_with(
            "[Info] Inputs for door1: Open, Close, Toggle, Stop, Reverse, Lock, Unlock"
        ),
        "{inputs:?}"
    );
    assert_eq!(
        run(&mut a, "inputs pad"),
        [format!(
            "[Info] Inputs for pad: {}",
            reg.get_input_names("trigger").join(", ")
        )]
    );
    assert_eq!(
        run(&mut a, "outputs lamp"),
        [format!(
            "[Info] Outputs for lamp: {}",
            reg.get_output_names("light").join(", ")
        )]
    );
    assert_eq!(run(&mut a, "outputs"), ["[Error] Usage: outputs <entity>"]);
    assert_eq!(
        run(&mut a, "inputs nobody"),
        ["[Error] Entity 'nobody' not found"]
    );
}

#[test]
fn connect_aims_by_uuid_is_one_undo_step_and_disconnect_filters() {
    let mut a = app("connect");
    let before = level(&a);
    assert_eq!(
        run(&mut a, "connect pad OnTrigger"),
        ["[Error] Usage: connect <source> <o> <target> <input> [delay] [param]"]
    );
    assert_eq!(
        run(&mut a, "connect pad OnTrigger lamp TurnOff soon"),
        ["[Error] Invalid delay 'soon' (must be a number)"]
    );
    assert_eq!(
        run(&mut a, "connect nobody OnTrigger lamp TurnOff"),
        ["[Error] Source 'nobody' not found"]
    );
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
        [
            "[Warning] Target 'ghost' not found (connection will still be created)",
            "[Info] Connected lamp.OnTurnedOn → ghost.Show"
        ]
    );
    assert!(a.connection_records(thing(&a, "lamp"))[0]
        .get("target_id")
        .is_none());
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
    assert_eq!(
        run(&mut a, "disconnect pad ontrigger DOOR1"),
        ["[Info] Removed 1 connection(s) from 'pad'"]
    );
    assert_eq!(
        run(&mut a, "disconnect pad OnStartTouch"),
        ["[Warning] No matching connections on 'pad'"]
    );
    assert_eq!(
        run(&mut a, "disconnect wall"),
        ["[Info] 'wall' has no I/O connections"]
    );
    assert_eq!(
        run(&mut a, "disconnect"),
        ["[Error] Usage: disconnect <source> [output] [target] [input]"]
    );
    assert_eq!(
        run(&mut a, "disconnect lamp"),
        ["[Info] Removed 1 connection(s) from 'lamp'"]
    );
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
    assert_eq!(
        run(&mut a, "spawn light"),
        ["[Info] Spawned light at [0, 100, 0] named 'Light_1'"]
    );
    assert_eq!(
        props(&a, "Light_1").get("type"),
        Some(&Value::Str("light".into()))
    );
    assert_eq!(
        run(&mut a, "spawn prop health 50"),
        ["[Info] Spawned Prop collection: health (value=50) named 'Prop_health_2'"]
    );
    let p = props(&a, "Prop_health_2");
    // A collectible is a prop_physics (`Prop.__new__`), still, no collision.
    assert_eq!(p.get("type"), Some(&Value::Str("prop_physics".into())));
    // Typed as text, saved as Python's `to_dict` heals it (an int).
    assert_eq!(p.get("collect_value"), Some(&Value::Int(50)));
    assert_eq!(
        p.get("sprite_path"),
        Some(&Value::Str("assets/sprites/health.png".into()))
    );
    assert_eq!(p.get("no_collision"), Some(&Value::Bool(true)));
    run(&mut a, "spawn prop gun2");
    let g = props(&a, "Prop_gun2_3");
    assert_eq!(
        (g.get("collect_type"), g.get("collect_item")),
        (
            Some(&Value::Str("item".into())),
            Some(&Value::Str("gun2".into()))
        )
    );
    assert_eq!(
        g.get("sprite_path"),
        Some(&Value::Str("assets/sprites/gun2.png".into()))
    );
    run(&mut a, "spawn prop key");
    assert_eq!(
        props(&a, "Prop_key_4").get("sprite_path"),
        Some(&Value::Str("assets/sprites/bluekey.png".into()))
    );
    run(&mut a, "spawn prop rockets");
    let rockets = props(&a, "Prop_rockets_5");
    assert_eq!(rockets.get("collect_value"), Some(&Value::Int(3)));
    assert_eq!(
        rockets.get("sprite_path"),
        Some(&Value::Str("assets/sprites/rockets.png".into()))
    );
    run(&mut a, "spawn prop sml_health");
    let small = props(&a, "Prop_sml_health_6");
    assert_eq!(small.get("collect_value"), Some(&Value::Int(5)));
    assert_eq!(
        small.get("sprite_path"),
        Some(&Value::Str("assets/sprites/sml_health.png".into()))
    );
    assert_eq!(
        run(&mut a, "spawn prop"),
        ["[Error] Usage: spawn prop <health|sml_health|ammo|rockets|gun1|gun2|gun3|custom1|custom2|key> [value]"]
    );
    assert_eq!(
        run(&mut a, "spawn worldchanger"),
        ["[Info] Spawned WorldChanger at [0, 40, 0] named 'WorldChanger_8'"]
    );
    assert_eq!(
        props(&a, "WorldChanger_8").get("target_map"),
        Some(&Value::Str("Simple_Map_Test.json".into()))
    );
    assert_eq!(
        run(&mut a, "spawn tree"),
        ["[Error] Unknown spawn type 'tree'. Try: prop, light, worldchanger or playerstart"]
    );
    // A PlayerStart stands on the floor ahead of the camera, selected.
    let shown = run(&mut a, "spawn playerstart second");
    assert!(
        shown[0].starts_with("[Info] Spawned PlayerStart 'second' at ["),
        "{shown:?}"
    );
    // The camera at (0, 150, 400) faces -Z: 160 ahead, nothing below, so
    // the feet stay at its height and the hull's centre is 50 above.
    assert!(
        shown[0].ends_with(", 200.0, 240.0] (feet at 150.0)"),
        "{shown:?}"
    );
    assert_eq!(a.ed.selection, [thing(&a, "second")]);
    assert_eq!(a.ed.world.things.len(), things + 8);
    for _ in 0..8 {
        undo(&mut a);
    }
    assert_eq!(level(&a), before);
}

#[test]
fn delete_removes_one_by_name_or_all_of_a_type_after_asking() {
    let mut a = app("delete");
    let before = level(&a);
    assert_eq!(
        run(&mut a, "delete"),
        ["[Error] Usage: delete <entity_name>  or  delete all <type>"]
    );
    assert_eq!(
        run(&mut a, "kill nobody"),
        ["[Error] Entity 'nobody' not found"]
    );
    assert_eq!(
        run(&mut a, "delete lamp2"),
        ["[Info] Deleted entity: lamp2"]
    );
    assert!(fio_app::console::find_by_name(&a.ed.world, "lamp2").is_none());
    undo(&mut a);
    assert_eq!(level(&a), before);
    assert_eq!(
        run(&mut a, "delete all monster"),
        ["[Info] No entities of type 'monster' found"]
    );
    // Asked first; nothing goes until the answer.
    assert!(run(&mut a, "delete all Light").is_empty());
    let crate::ui::Dialog::DeleteAll {
        objects,
        type_name,
        question,
    } = std::mem::replace(&mut a.ui.dialog, crate::ui::Dialog::None)
    else {
        panic!("no question")
    };
    assert_eq!(
        question,
        "2 Light entities will be deleted.\n\nAre you sure?"
    );
    a.delete_all_answered(objects.clone(), &type_name, false);
    assert_eq!(
        a.ui.console.entries().back().unwrap().plain(),
        "[Info] Delete cancelled"
    );
    assert_eq!(level(&a), before);
    a.delete_all_answered(objects, &type_name, true);
    assert_eq!(
        a.ui.console.entries().back().unwrap().plain(),
        "[Info] Deleted 2 Light entity(s)"
    );
    assert_eq!(a.ed.world.things.len(), 4);
    undo(&mut a);
    assert_eq!(level(&a), before);
    // A brush's kind counts, as does a door's display name.
    run(&mut a, "delete all door");
    let crate::ui::Dialog::DeleteAll { question, .. } = &a.ui.dialog else {
        panic!()
    };
    assert_eq!(question, "1 Door entity will be deleted.\n\nAre you sure?");
}

#[test]
fn tint_sets_and_clears_as_undoable_edits() {
    let mut a = app("tint");
    let before = level(&a);
    assert_eq!(
        run(&mut a, "tint wall"),
        ["[Error] Usage: tint <name> <R> <G> <B>  or  tint <name> clear"]
    );
    assert_eq!(
        run(&mut a, "tint wall 1 2"),
        ["[Error] Usage: tint <name> <R> <G> <B>  (values 0-255)"]
    );
    assert_eq!(
        run(&mut a, "tint wall 1 x 2"),
        ["[Error] R, G, B must be integers 0-255"]
    );
    assert_eq!(
        run(&mut a, "tint wall 300 -4 7"),
        ["[Info] Set tint on 'wall' to (255, 0, 7)"]
    );
    assert_eq!(
        props(&a, "wall").get("tint"),
        Some(&fio_json::parse("[255, 0, 7]").unwrap())
    );
    assert_eq!(
        run(&mut a, "tint lamp 9 9 9"),
        ["[Info] Set tint on 'lamp' to (9, 9, 9)"]
    );
    assert_eq!(
        run(&mut a, "tint wall CLEAR"),
        ["[Info] Cleared tint on 'wall'"]
    );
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
            "[Info]   'A' → 'B' [ACTIVE] at (10, 20, 30) colour=(1, 2, 3)",
            "[Info]   'B' → 'A' [ACTIVE] at (40, 20, 30) colour=(255, 255, 255)",
            "[Info]   'C' → '' [inactive] at (80, 20, 30) colour=(255, 255, 255)",
        ]
    );
    // Linking C to A brings A and B to C's state (inactive).
    assert_eq!(
        run(&mut a, "portal_link C A"),
        ["[Info] Portal 'C' linked to 'A'"]
    );
    for n in ["A", "B", "C"] {
        assert_eq!(props(&a, n).get("active"), Some(&Value::Bool(false)), "{n}");
    }
    assert_eq!(
        run(&mut a, "portal_enable B"),
        ["[Info] Portal 'B' enabled"]
    );
    for n in ["A", "B", "C"] {
        assert_eq!(props(&a, n).get("active"), Some(&Value::Bool(true)), "{n}");
    }
    assert_eq!(
        run(&mut a, "portal_disable nobody"),
        ["[Error] Portal 'nobody' not found"]
    );
    assert_eq!(
        run(&mut a, "portal_link A Z"),
        ["[Info] Portal 'A' linked to 'Z' (target does not exist yet)"]
    );
    assert_eq!(
        run(&mut a, "portal_color B 0 128 999"),
        ["[Info] Portal 'B' colour set to (0, 128, 255)"]
    );
    assert_eq!(
        run(&mut a, "portal_color lamp 1 1 1"),
        ["[Error] Portal 'lamp' not found"]
    );
    assert_eq!(
        run(&mut a, "portal_create P Q 100 0 -50"),
        ["[Info] Created portal pair: 'P' ↔ 'Q' at (100, 0, -50)"]
    );
    let ObjectRef::Thing(p) = thing(&a, "P") else {
        panic!()
    };
    assert_eq!(
        a.ed.world.things.pos[a.ed.world.things.row(p).unwrap()].x,
        36.0
    );
    assert_eq!(
        props(&a, "Q").get("portal_target"),
        Some(&Value::Str("P".into()))
    );
    assert_eq!(
        run(&mut a, "portal_delete P and_pair"),
        ["[Info] Deleted portal(s): P, Q"]
    );
    assert_eq!(
        run(&mut a, "portal_create"),
        [
            "[Error] Usage: portal_create <name1> <name2> [x y z]",
            "[Info]   Creates two linked portals. Optional position defaults to camera/PlayerStart",
        ]
    );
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
        [
            "[Info] View distance: 4096 units",
            "[Info] Fog: 2458 → 3768 (opaque), clip at 4096"
        ]
    );
    assert_eq!(
        run(&mut a, "farplane 100"),
        [
            "[Warning] View distance clamped to 500 units.",
            "[Info] Fog: 300 → 460 (opaque), clip at 500"
        ]
    );
    assert_eq!(
        run(&mut a, "viewdistance 8000"),
        [
            "[Info] View distance: 8000 units",
            "[Info] Fog: 4800 → 7360 (opaque), clip at 8000"
        ]
    );
    assert_eq!(
        run(&mut a, "r_viewdistance far"),
        ["[Error] Usage: r_viewdistance <units>"]
    );
    assert_eq!(
        run(&mut a, "fogend 9000"),
        [
            "[Warning] Fog end pulled back to 7840: it must go opaque before the 8000 clip, or geometry pops.",
            "[Info] Fog: 4800 → 7840 (opaque), clip at 8000",
        ]
    );
    assert_eq!(
        run(&mut a, "r_fogstart 1000"),
        ["[Info] Fog: 1000 → 7840 (opaque), clip at 8000"]
    );
    assert_eq!(
        run(&mut a, "fogdist 2000 3000"),
        ["[Info] Fog: 2000 → 3000 (opaque), clip at 8000"]
    );
    assert_eq!(
        run(&mut a, "r_fogdistance auto"),
        [
            "[Info] Fog distance tracking the view distance again.",
            "[Info] Fog: 4800 → 7360 (opaque), clip at 8000"
        ]
    );
    assert_eq!(
        run(&mut a, "fogdensity"),
        ["[Info] Fog density: 0.0000  (linear ramp)"]
    );
    assert_eq!(
        run(&mut a, "fogdensity 0.002"),
        ["[Info] Fog density: 0.0020"]
    );
    assert_eq!(
        run(&mut a, "r_fogcolor"),
        ["[Info] Fog colour: [0.10, 0.10, 0.15]"]
    );
    assert_eq!(
        run(&mut a, "r_clearcolor 255 128 0"),
        ["[Info] Fog colour: [1.00, 0.50, 0.00] (also the background past the far plane)"]
    );
    assert_eq!(
        run(&mut a, "fogcolour 1 2"),
        ["[Error] Usage: r_fogcolor <r> <g> <b>   (0-255 or 0.0-1.0)"]
    );
    assert_eq!(
        run(&mut a, "ambient 51"),
        ["[Info] Ambient light: [0.20, 0.20, 0.20]"]
    );
    assert_eq!(
        run(&mut a, "r_ambient 0.1 0.2 0.3"),
        ["[Info] Ambient light: [0.10, 0.20, 0.30]"]
    );
    assert_eq!(
        run(&mut a, "ambient 0.1 0.2"),
        ["[Error] Usage: ambient <level> | <r> <g> <b> | off | default"]
    );
    assert_eq!(
        run(&mut a, "ambient off"),
        ["[Info] Ambient light: [0.00, 0.00, 0.00]"]
    );
    assert_eq!(
        run(&mut a, "distancefog off"),
        [
            "[Info] Distance fog: OFF",
            "[Warning] With fog off, geometry will pop at the far plane (8000 units)."
        ]
    );
    assert_eq!(run(&mut a, "r_distancefog"), ["[Info] Distance fog: ON"]);
    // What the renderer is handed.
    let u = a.ui.view_distance.uniform();
    assert_eq!((u.far, u.fog), (8000.0, [4800.0, 7360.0, 0.002, 1.0]));
    assert_eq!(u.color, [1.0, 128.0 / 255.0, 0.0].map(|c: f64| c as f32));
    a.ui.settings.quality = Some(fio_app::quality::Quality::High);
    assert_eq!(
        run(&mut a, "r_list"),
        ["[Info] === Current Render Settings ===\n\nQuality: High\nLighting: Simple\nDisplay: Textured\nShadows: OFF\nWater quality cap: per brush\n--- View Distance & Fog ---\nView Distance: 8000\nDistance Fog: ON\nFog Start: 4800 (auto)\nFog End: 7360 (auto)\nFog Density: 0.0020\nFog Colour: [1.00, 0.50, 0.00]\nAmbient Light: [0.00, 0.00, 0.00]"]
    );
}

/// The bottom bar's Cull Dist and `r_viewdistance` are one setting.
#[test]
fn cull_dist_and_the_console_set_the_same_view_distance() {
    let mut a = app("culldist");
    run(&mut a, "r_viewdistance 1500");
    assert_eq!(a.ui.view_distance.distance(), 1500.0);
    a.set_cull_distance(1750.0);
    assert!(run(&mut a, "r_viewdistance")[0].contains("1750"));
    assert_eq!(a.ui.view_distance.uniform().far, 1750.0);
    a.set_cull_distance(1.0);
    assert_eq!(a.ui.view_distance.distance(), 500.0);
    // Not playing: nothing of a world's own bounds it.
    a.sync_view_limit();
    assert_eq!(a.ui.view_distance.limit(), None);
}

/// While Play's ticks run on their own thread the view still ends where the
/// loaded world does (it opened to the view distance, 3768 of 4096, with
/// nothing loaded past 2048).
#[test]
fn the_view_ends_with_the_loaded_world_while_the_ticks_run() {
    let mut a = app_with(
        "horizon",
        r#",
    {"type": "bigworld", "pos": [0, 0, 0], "properties": {"id": "bw", "activation_radius": 2048.0, "show_cell_debug": true}}"#,
    );
    a.toggle_play();
    a.grabbed = true;
    for frame in 0..3 {
        a.play_frame(1.0 / 60.0);
        assert!(a.playing() && a.session.is_none(), "the ticks are away");
        a.sync_view_limit();
        assert_eq!(a.ui.view_distance.limit(), Some(2048.0), "frame {frame}");
        let shown = &a.big_world.as_ref().expect("the overlay").lines;
        assert!(shown.contains(&("Visual Horizon", "2048".to_string())));
    }
    a.sim_home();
    a.toggle_play();
    a.sync_view_limit();
    assert_eq!(a.ui.view_distance.limit(), None);
}

/// Big World's overlay has Python's rows, and the view ends where the world
/// round each player does: from overhead, fitted to their screen.
#[test]
fn big_world_says_how_far_is_seen_and_what_ground_is_held() {
    let switch = r#",
    {"type": "bigworld", "pos": [0, 0, 0], "properties": {"id": "bw", "activation_radius": 2048.0, "show_cell_debug": true, "terrain_fill": true}}"#;
    let rows = |a: &mut App| {
        a.session.as_mut().unwrap().tick_on(&mut a.ed.world);
        a.sync_view_limit();
        a.sync_big_world();
        let mut lines = a.big_world.as_ref().unwrap().lines.clone();
        lines.retain(|(k, _)| {
            ["Radius", "Horizon", "Chunks"]
                .iter()
                .any(|w| k.ends_with(w))
        });
        lines
            .into_iter()
            .map(|(k, v)| format!("{k}: {v}"))
            .collect::<Vec<_>>()
    };
    let mut a = app_with("bigworld", switch);
    a.toggle_play();
    assert_eq!(
        rows(&mut a),
        [
            "Configured Radius: 2048",
            "Visual Horizon: 2048",
            "Effective Radius: 2048"
        ]
    );
    a.session
        .as_mut()
        .unwrap()
        .set_camera_mode(fio_sim::play_camera::CameraMode::Overhead);
    assert_eq!(
        rows(&mut a),
        [
            "Configured Radius: 2048",
            "Visual Horizon: 2496",
            "Effective Radius: 1920"
        ]
    );
    assert_eq!(a.ui.view_distance.limit(), Some(2496.0));
    a.toggle_play();
    a.sync_view_limit();
    assert_eq!(a.ui.view_distance.limit(), None);

    // With a terrain, its chunks (none is built without a frame).
    let ground = format!(
        r#"{switch}], "terrain_data": {{"enabled": true, "solid": true, "chunk_size": 1024}}, "more": ["#
    );
    let mut a = app_with("bigworld-ground", &ground);
    a.toggle_play();
    assert_eq!(
        rows(&mut a).last().unwrap(),
        "Terrain Chunks: 0 (stream on)"
    );
}

#[test]
fn saves_lists_the_save_files_with_their_map() {
    let mut a = app("saves");
    assert_eq!(run(&mut a, "saves"), ["[Info] No saved games found."]);
    let dir = a.root.join("saves");
    std::fs::write(
        dir.join("b.fiosave"),
        r#"{"map": "maps/Key_Test.json", "saved_at": "2026-12-01T10:00:00"}"#,
    )
    .unwrap();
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
fn cam_picks_a_camera_or_steps_to_the_next() {
    use fio_sim::play_camera::CameraMode::*;
    let mut a = app("cam");
    assert_eq!(
        run(&mut a, "cam 2"),
        ["[Error] Command 'cam' can only be used in Play Mode."]
    );
    // View > Camera's choice while editing is what Play starts with.
    a.set_camera_mode(ThirdPerson);
    a.toggle_play();
    let mode = |a: &App| a.session.as_ref().unwrap().players.camera.mode();
    assert_eq!(mode(&a), ThirdPerson);
    assert_eq!(
        run(&mut a, "cam 1"),
        ["[Info] Camera tweening to First Person over 1s"]
    );
    for (line, want, said) in [
        ("cam 2 0", ThirdPerson, "switched to Third Person"),
        ("cam 3 0.5", Overhead, "tweening to Overhead over 0.5s"),
        ("cam 1", FirstPerson, "tweening to First Person over 1s"),
        ("cam", ThirdPerson, "tweening to Third Person over 1s"),
        ("cam 0", Overhead, "switched to Overhead"),
        ("camera", FirstPerson, "tweening to First Person over 1s"),
        ("cam topdown 2", Overhead, "tweening to Overhead over 2s"),
    ] {
        assert_eq!(
            run(&mut a, line),
            [format!("[Info] Camera {said}")],
            "{line}"
        );
        assert_eq!((mode(&a), a.ui.camera_mode), (want, want), "{line}");
    }
    assert_eq!(
        run(&mut a, "cam sideways 0")[0],
        "[Warning] cam: ignoring unknown argument 'sideways'"
    );
}

#[test]
fn play_commands_noclip_physics_and_edits_stop_puts_back() {
    let mut a = app("play");
    assert_eq!(
        run(&mut a, "noclip"),
        ["[Error] Command 'noclip' can only be used in Play Mode."]
    );
    assert_eq!(
        run(&mut a, "physics off"),
        ["[Error] Command 'physics' can only be used in Play Mode."]
    );
    let before = level(&a);
    a.toggle_play();
    assert!(a.session.is_some(), "the map has a PlayerStart");
    assert_eq!(run(&mut a, "noclip"), ["[Info] Noclip set to OFF"]);
    assert!(!a.session.as_ref().unwrap().players.body.physics_enabled);
    assert_eq!(run(&mut a, "physics on"), ["[Info] Physics set to ON"]);
    assert_eq!(run(&mut a, "physics"), ["[Info] Physics set to OFF"]);
    assert!(!a.session.as_ref().unwrap().players.body.physics_enabled);
    // What is deleted in Play comes back at Stop.
    assert_eq!(run(&mut a, "delete lamp"), ["[Info] Deleted entity: lamp"]);
    a.toggle_play();
    assert_eq!(
        level(&a),
        before,
        "Stop brings back what was deleted in Play"
    );
    a.toggle_play();
    // What is taken from the map, or wired anew, is so for this Play.
    let (things, wires) = (a.ed.world.things.len(), level(&a));
    assert_eq!(
        run(&mut a, "connect lamp OnTurnedOn A Disable 1.5")[0],
        "[Info] Connected lamp.OnTurnedOn → A.Disable (delay=1.5)"
    );
    assert_ne!(level(&a), wires);
    assert_eq!(
        run(&mut a, "disconnect lamp OnTurnedOn")[0],
        "[Info] Removed 1 connection(s) from 'lamp'"
    );
    assert_eq!(
        run(&mut a, "portal_create P Q 10 20 30")[0],
        "[Info] Created portal pair: 'P' ↔ 'Q' at (10, 20, 30)"
    );
    assert_eq!(
        run(&mut a, "portal_delete P and_pair")[0],
        "[Info] Deleted portal(s): P, Q"
    );
    assert_eq!(
        run(&mut a, "connect lamp OnTurnedOn A Disable")[0],
        "[Info] Connected lamp.OnTurnedOn → A.Disable"
    );
    assert_eq!(a.ed.world.things.len(), things);
    // What is spawned in Play is the session's.
    let things = a.ed.world.things.len();
    assert_eq!(
        run(&mut a, "spawn light")[0],
        "[Info] Spawned light at [0, 100, 0] named 'Light_1'"
    );
    assert_eq!(a.ed.world.things.len(), things + 1);
    assert_eq!(
        run(&mut a, "spawn playerstart"),
        ["[Error] A PlayerStart is placed in the editor: stop Play first"]
    );
    // Property writes in Play go to the running World and come back at Stop.
    assert_eq!(
        run(&mut a, "tint lamp 1 2 3"),
        ["[Info] Set tint on 'lamp' to (1, 2, 3)"]
    );
    assert_eq!(
        run(&mut a, "set lamp intensity 7"),
        ["[Info] Set lamp.intensity = 7"]
    );
    assert_eq!(
        run(&mut a, "portal_disable A"),
        ["[Info] Portal 'A' disabled"]
    );
    assert_eq!(props(&a, "B").get("active"), Some(&Value::Bool(false)));
    assert_eq!(run(&mut a, "delete lamp"), ["[Info] Deleted entity: lamp"]);
    assert_eq!(
        run(&mut a, "delete lamp"),
        ["[Error] Entity 'lamp' not found"]
    );
    a.toggle_play();
    assert_eq!(
        level(&a),
        before,
        "Stop restores what the console wrote in Play"
    );
    assert!(
        a.ed.history.undo_label().is_none(),
        "nothing written in Play is an undo step"
    );
}

/// The owner's two Advanced knobs (Rust additions, no Python oracle):
/// `r_parallax` and `r_lodbias` (also `image_lodBias`, in any case) print,
/// set, refuse what is not a number, clamp, and are saved to settings.
#[test]
fn parallax_and_lod_bias_set_clamp_and_save() {
    let mut a = app("knobs");
    a.lighting = fio_app::quality::Lighting::Full;
    assert_eq!(run(&mut a, "r_parallax"), ["[Info] Parallax scale: 1"]);
    assert_eq!(run(&mut a, "r_parallax 2"), ["[Info] Parallax scale: 2"]);
    assert_eq!(a.ui.settings.parallax, 2.0);
    assert_eq!(run(&mut a, "r_parallax 0"), ["[Info] Parallax scale: off"]);
    assert_eq!(
        run(&mut a, "r_parallax 0.5"),
        ["[Info] Parallax scale: 0.5"]
    );
    assert_eq!(
        run(&mut a, "r_parallax -1"),
        ["[Error] Parallax scale cannot be negative (0 turns it off)."]
    );
    assert_eq!(
        run(&mut a, "r_parallax deep"),
        ["[Error] Usage: r_parallax <scale>   (0 = off, 1 = default, at most 4)"]
    );
    assert_eq!(
        run(&mut a, "r_parallax inf"),
        ["[Error] Usage: r_parallax <scale>   (0 = off, 1 = default, at most 4)"]
    );
    assert_eq!(
        run(&mut a, "r_parallax 9"),
        [
            "[Warning] Parallax scale clamped to 4.",
            "[Info] Parallax scale: 4"
        ]
    );
    assert_eq!(a.ui.settings.parallax, 4.0);
    assert_eq!(run(&mut a, "r_lodbias"), ["[Info] Texture LOD bias: 0"]);
    assert_eq!(run(&mut a, "r_lodbias -3"), ["[Info] Texture LOD bias: -3"]);
    assert_eq!(
        run(&mut a, "image_lodBias 2.5"),
        ["[Info] Texture LOD bias: 2.5"]
    );
    assert_eq!(
        run(&mut a, "IMAGE_LODBIAS -40"),
        [
            "[Warning] Texture LOD bias clamped to -16.",
            "[Info] Texture LOD bias: -16"
        ]
    );
    assert_eq!(
        run(&mut a, "image_lodbias nan"),
        ["[Error] Usage: image_lodbias <bias>   (negative sharper, positive blurrier, -16..16)"]
    );
    assert_eq!(a.ui.settings.lod_bias, -16.0);
    // Saved, and read back by a fresh load of the settings.
    let text = a.ui.settings.read_text();
    assert_eq!(fio_app::hd_material::parallax_from_settings(&text), 4.0);
    assert_eq!(fio_app::hd_material::lod_bias_from_settings(&text), -16.0);
    // Lit simply it still sets, and says what it is for.
    a.lighting = fio_app::quality::Lighting::Simple;
    assert_eq!(
        run(&mut a, "r_parallax 1"),
        ["[Info] Parallax scale: 1 (shows with full lighting only; the view is lit simply)"]
    );
    assert!(run(&mut a, "help")[0]
        .lines()
        .any(|l| l.starts_with("r_lodbias / image_lodbias ")));
}

/// Every command of Python's either runs here or says why it does not
/// (`UNAVAILABLE`), and none is on both lists.
#[test]
fn a_command_of_pythons_runs_or_says_why_not() {
    use fio_app::console::{unavailable, ACCEPTED, PYTHON_COMMANDS, UNAVAILABLE};
    let mut a = app("absent");
    for c in PYTHON_COMMANDS {
        assert_ne!(ACCEPTED.contains(c), unavailable(c).is_some(), "'{c}'");
    }
    for name in UNAVAILABLE.iter().flat_map(|(names, _)| names.iter()) {
        assert!(
            PYTHON_COMMANDS.contains(name),
            "'{name}' is not a command of Python's"
        );
        let said = run(&mut a, name);
        assert_eq!(
            said,
            [format!(
                "[Warning] '{name}' is not in this version of Fio: {}.",
                unavailable(name).unwrap()
            )]
        );
    }
    assert_eq!(
        run(&mut a, "zzz"),
        ["[Error] Unknown command: zzz. Type 'help' for list."]
    );
}

/// `bind`: names a key as Qt does, saves it as Python does, asks before it
/// replaces, and the key runs the command.
#[test]
fn bind_saves_a_key_and_the_key_runs_its_command() {
    // (`Ctrl` in a shortcut is Command on a Mac, as in Qt.)
    use winit::keyboard::ModifiersState as Held;
    let (ctrl, held) = if cfg!(target_os = "macos") {
        (egui::Modifiers::MAC_CMD, Held::SUPER)
    } else {
        (egui::Modifiers::CTRL, Held::CONTROL)
    };
    let mut a = app("bind");
    assert_eq!(
        run(&mut a, "bind f6"),
        ["[Error] Usage: bind <key> <command>"]
    );
    assert_eq!(
        run(&mut a, "bind foo help"),
        ["[Error] bind: 'foo' is not a key (try F5, K or Ctrl+K)"]
    );
    assert_eq!(
        run(&mut a, "bind ctrl+k r_waterquality cheap"),
        ["[Info] Bound 'Ctrl+K' to 'r_waterquality cheap'"]
    );
    assert_eq!(
        fio_app::key_bindings::load(&a.ui.settings.read_text()),
        [("Ctrl+K".to_string(), "r_waterquality cheap".to_string())]
    );
    // A key taken: asked; No keeps it, Yes replaces it.
    assert!(run(&mut a, "bind Ctrl+K saves").is_empty());
    let crate::ui::Dialog::BindOver { key, old, command } =
        std::mem::replace(&mut a.ui.dialog, crate::ui::Dialog::None)
    else {
        panic!("no question")
    };
    assert_eq!(
        (key.as_str(), old.as_str(), command.as_str()),
        ("Ctrl+K", "r_waterquality cheap", "saves")
    );
    let press = |a: &mut App, key: egui::Key, modifiers: egui::Modifiers| {
        let ctx = egui::Context::default();
        let ev = egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        ctx.run_ui(
            egui::RawInput {
                events: vec![ev],
                ..Default::default()
            },
            |ui| a.bound_keys(ui.ctx()),
        )
        .textures_delta
        .clear();
    };
    press(&mut a, egui::Key::K, egui::Modifiers::NONE);
    assert!(!a.scene.water_cheap, "K alone is another key");
    press(&mut a, egui::Key::K, ctrl);
    assert!(a.scene.water_cheap);
    a.set_binding(key, command);
    assert_eq!(a.tools.binds, [("Ctrl+K".to_string(), "saves".to_string())]);
    press(&mut a, egui::Key::K, ctrl);
    assert_eq!(
        a.ui.console.entries().back().unwrap().plain(),
        "[Info] No saved games found."
    );
    // In Play the keys go by position.
    a.mods = Default::default();
    a.set_binding("E".into(), "use".into());
    assert!(a.play_binding(winit::keyboard::KeyCode::KeyE));
    assert!(!a.gui_play.wants_use(), "nothing to use while editing");
    a.press_use();
    assert!(a.gui_play.wants_use());
    a.mods = held;
    assert!(a.play_binding(winit::keyboard::KeyCode::KeyK));
    assert!(!a.play_binding(winit::keyboard::KeyCode::KeyL));
    // With no arguments its dialog, which takes the next key pressed.
    assert!(run(&mut a, "bind").is_empty());
    let ctx = egui::Context::default();
    let ev = egui::Event::Key {
        key: egui::Key::F7,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::SHIFT,
    };
    ctx.run_ui(
        egui::RawInput {
            events: vec![ev],
            ..Default::default()
        },
        |ui| a.bind_dialog(ui.ctx()),
    )
    .textures_delta
    .clear();
    let crate::ui::Dialog::Bind { key, listening, .. } = &a.ui.dialog else {
        panic!("no dialog")
    };
    assert_eq!((key.as_str(), *listening), ("Shift+F7", false));
    // A map cannot bind keys.
    a.console_command("bind F9 quit", true);
    assert_eq!(
        a.ui.console.entries().back().unwrap().plain(),
        "[Error] 'bind' cannot be run by map logic."
    );
}

#[test]
fn missing_lists_what_was_looked_for_and_not_found() {
    let mut a = app("missing");
    assert_eq!(run(&mut a, "missing"), ["[Info] No missing files."]);
    assert_eq!(
        run(&mut a, "missing all"),
        ["[Error] Usage: missing [clear]"]
    );
    // A brush's texture, named by the brush that wears it, and a sound.
    run(&mut a, "set wall texture nowhere/gone.png");
    a.scene.textures = Some(fio_app::textures::Textures::new(
        &fio_sim::assets::default_project_root(),
    ));
    let wall = {
        let ObjectRef::Brush(h) = thing(&a, "wall") else {
            panic!()
        };
        let w = &mut a.ed.world;
        let r = w.brushes.row(h).unwrap();
        fio_geometry::faces::face_textures(&w.brushes.records[r])
    };
    let t = a.scene.textures.as_mut().unwrap();
    t.preload(
        wall.iter()
            .map(String::as_str)
            .chain(["nowhere/lost.png", "caulk.jpg"]),
    );
    t.preload(["nowhere/lost.png"]);
    a.audio.view.library.wanted_by = "entity bell".into();
    let _ = a.audio.view.library.get("dong.wav");
    let before = a.ui.console.entries().len();
    a.drain_missing();
    let toasts: Vec<String> =
        a.ui.console
            .entries()
            .iter()
            .skip(before)
            .map(Entry::plain)
            .collect();
    assert!(
        toasts.contains(&"Missing texture assets/textures/nowhere/lost.png".to_string()),
        "{toasts:?}"
    );
    assert!(toasts.iter().any(|t| t.starts_with("Missing sound assets/sounds/dong.wav (wanted by: entity bell)")), "{toasts:?}");
    a.drain_missing();
    assert_eq!(
        a.ui.console.entries().len(),
        before + toasts.len(),
        "told once"
    );
    let listed = run(&mut a, "missing");
    assert_eq!(listed.len(), 1, "one group: {listed:?}");
    assert!(
        listed[0].contains(&format!("Missing files: {}", toasts.len())),
        "{listed:?}"
    );
    assert!(
        listed[0].contains(
            "texture: assets/textures/nowhere/lost.png -- wanted by unknown (asked for 1x)"
        ),
        "{listed:?}"
    );
    assert_eq!(
        run(&mut a, "missing clear"),
        [format!("[Info] Forgot {} missing file(s): each is reported again the next time it is looked for.", toasts.len())]
    );
    a.scene
        .textures
        .as_mut()
        .unwrap()
        .preload(["nowhere/lost.png"]);
    a.drain_missing();
    // The same words within 2 s: counted on the first toast's card.
    let again = "Missing texture assets/textures/nowhere/lost.png  \u{d7}2";
    assert!(a.ui.console.entries().iter().any(|e| e.plain() == again));
}

#[test]
fn renderer_switches_set_what_the_renderer_reads() {
    let mut a = app("switches");
    assert_eq!(
        run(&mut a, "waterquality"),
        ["[Info] Water quality: cheap (all water)"]
    );
    assert!(a.scene.water_cheap);
    assert!(run(&mut a, "r_list")[0].contains("\nWater quality cap: cheap (all water)\n"));
    assert_eq!(
        run(&mut a, "r_waterquality Expensive"),
        ["[Info] Water quality: per brush"]
    );
    assert_eq!(
        run(&mut a, "waterquality high"),
        ["[Warning] Usage: waterquality [cheap|expensive]"]
    );
    assert!(!a.scene.water_cheap);
    assert_eq!(
        run(&mut a, "reflections"),
        ["[Info] Screen-space reflections set to OFF"]
    );
    assert_eq!(
        (a.scene.no_reflections, a.ui.status.as_str()),
        (true, "Reflections: OFF")
    );
    assert_eq!(
        run(&mut a, "reflections on"),
        ["[Info] Screen-space reflections set to ON"]
    );
    assert_eq!(
        run(&mut a, "reflections 2"),
        ["[Error] Usage: reflections [1|0]"]
    );
    assert!(!a.scene.no_reflections);
    // Radiosity: off at first; it shows nowhere here (simple lighting, no sky).
    let only = " (it shows only with full lighting, under a sky)";
    assert!(!a.scene.radiosity());
    assert_eq!(
        run(&mut a, "radiosity"),
        [format!("[Info] Radiosity: on{only}")]
    );
    a.lighting = fio_app::quality::Lighting::Full;
    a.scene.look.sky = fio_app::hd::Sky::Panorama;
    // (Alone it is on each time, and never switches over.)
    for (line, on) in [
        ("radiosity", true),
        ("radiosity off", false),
        ("radiosity 1", true),
        ("radiosity 0", false),
        ("radiosity ON", true),
    ] {
        let says = format!("Radiosity: {}", if on { "on" } else { "off" });
        assert_eq!(run(&mut a, line), [format!("[Info] {says}")]);
        assert_eq!((a.scene.radiosity(), &a.ui.status), (on, &says));
    }
    // How many bounces is not to be chosen.
    for line in ["radiosity 4", "radiosity -1", "radiosity much"] {
        assert_eq!(run(&mut a, line), ["[Error] Usage: radiosity [1|0]"]);
        assert!(a.scene.radiosity());
    }
    a.lighting = fio_app::quality::Lighting::Simple;
    assert_eq!(
        run(&mut a, "radiosity off"),
        [format!("[Info] Radiosity: off{only}")]
    );
    assert_eq!(
        run(&mut a, "decalfade"),
        ["[Info] Decal reflection fade: 1536 units"]
    );
    assert_eq!(
        run(&mut a, "decalfade 800"),
        ["[Info] Decal reflection fade set to 800 units"]
    );
    assert_eq!(
        (a.scene.placed.fade, a.ui.status.as_str()),
        (Some(800.0), "Decal reflections fade: 800 units")
    );
    assert_eq!(
        run(&mut a, "decalfade 0"),
        ["[Info] Decal reflection fade set to off"]
    );
    assert_eq!(
        run(&mut a, "decalfade far"),
        ["[Error] Usage: decalfade <distance>  (0 = no decal reflections)"]
    );
    // VSync is saved; absent, it is on.
    assert!(a.ui.settings.vsync());
    assert_eq!(run(&mut a, "vsync"), ["[Info] VSync: OFF"]);
    assert_eq!(
        fio_app::settings::get_ini(&a.ui.settings.read_text(), "Display", "vsync").as_deref(),
        Some("False")
    );
    assert_eq!(run(&mut a, "r_vsync"), ["[Info] VSync: ON"]);
    assert_eq!(
        run(&mut a, "r_presentation"),
        ["[Info] window  no frames recorded"]
    );
    assert_eq!(
        run(&mut a, "r_presentation reset"),
        ["[Info] Presentation timings cleared"]
    );
}

#[test]
fn pos_shows_and_hides_the_position() {
    let mut a = app("pos");
    assert_eq!(run(&mut a, "pos"), ["[Info] Camera position shown"]);
    assert!(a.tools.pos);
    assert_eq!(run(&mut a, "pos"), ["[Info] Camera position hidden"]);
    assert!(!a.tools.pos);
}

const IMP: &str = r#",
    {"type": "monster", "pos": [100, 64, 100], "properties": {"name": "imp", "id": "t-imp"}}"#;

/// `sg`, `hitboxes` and `debugsounds`: what they say, what they give the
/// scene to draw, and that Stop ends the first two.
#[test]
fn debug_drawing_is_play_only_and_ends_with_it() {
    let mut a = app_with("debugdraw", IMP);
    a.ui.ground_grid = false; // the editor's own lines
    assert_eq!(
        run(&mut a, "sg"),
        ["[Error] Command 'sg' can only be used in Play Mode."]
    );
    assert_eq!(
        run(&mut a, "hitboxes"),
        ["[Error] Command 'hitboxes' can only be used in Play Mode."]
    );
    assert_eq!(
        run(&mut a, "debugsounds maybe"),
        ["[Error] Usage: debugsounds [on|off]"]
    );
    assert_eq!(
        run(&mut a, "debugsounds"),
        ["[Info] Sound reach display set to ON"]
    );
    assert_eq!(a.ui.status, "Debug Sounds: ON");
    a.toggle_play();
    a.sync_scene();
    assert!(a.scene.debug.is_empty(), "no noise yet");
    assert_eq!(run(&mut a, "sg"), ["[Info] Spatial grid display set to ON"]);
    a.sync_scene();
    let cells = a.session.as_ref().unwrap().grid.cells().len();
    assert!(cells > 0);
    assert_eq!(a.scene.debug.lines.len(), 4 * cells);
    assert_eq!(
        run(&mut a, "hitboxes on"),
        ["[Info] Monster hitboxes set to ON"]
    );
    assert_eq!(
        run(&mut a, "hitboxes maybe"),
        ["[Error] Usage: hitboxes [1|0]"]
    );
    a.sync_scene();
    assert_eq!(
        a.scene.debug.over.len(),
        3 * fio_app::debug_draw::HIT_SEGMENTS,
        "one monster"
    );
    let s = a.session.as_mut().unwrap();
    let now = s.clock;
    s.monsters
        .combat
        .noise
        .emit([0.0, 100.0, 300.0], "gunfire", 1.0, now);
    a.sync_scene();
    assert_eq!(
        a.scene.debug.fills.len(),
        3 * fio_app::debug_draw::SOUND_RAYS
    );
    a.toggle_play();
    a.sync_scene();
    assert!(a.scene.debug.is_empty());
    assert!(!a.tools.grid && !a.tools.hitboxes && a.tools.sounds);
}

/// With "Restore the world when leaving Play" off, what the console made of
/// the map in Play is the map's, and can be undone.
#[test]
fn what_the_console_deletes_and_spawns_in_a_kept_play_can_be_undone() {
    let mut a = app_with("keptplay", IMP);
    a.ui.settings.prefs.restore_world = false;
    let (before, things) = (level(&a), a.ed.world.things.len());
    a.toggle_play();
    run(&mut a, "spawn light");
    run(&mut a, "spawn light");
    run(&mut a, "delete imp");
    let id = a.uuid_of(thing(&a, "Light_2"));
    a.toggle_play();
    assert_eq!(a.ed.world.things.len(), things + 1);
    assert_eq!(a.uuid_of(thing(&a, "Light_2")), id);
    assert!(fio_app::console::find_by_name(&a.ed.world, "imp").is_none());
    a.edit_now(fio_editor::Command::Undo);
    a.edit_now(fio_editor::Command::Undo);
    assert_eq!(level(&a), before);
}

/// `pick` takes the object in the middle of the view, says what it is and
/// finds its wires.
#[test]
fn a_click_in_the_frozen_view_picks_what_is_under_it() {
    let mut a = app_with("pickclick", IMP);
    a.toggle_play();
    run(&mut a, "pick");
    let imp = thing(&a, "imp");
    let at = a
        .session
        .as_ref()
        .unwrap()
        .position_now(&a.ed.world, imp)
        .unwrap();
    let mut cam = a.cam;
    cam.pos = [at[0] as f32, at[1] as f32, at[2] as f32 + 200.0];
    (cam.yaw, cam.pitch) = (-std::f32::consts::FRAC_PI_2, 0.0);
    a.play_cam = Some(cam);
    let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(400.0, 300.0));
    a.console_pick_at(rect.center(), rect);
    assert_eq!(a.console_pick.as_ref().unwrap().selected, Some(imp));
    assert!(a.ui.console_overlay);
    let said = a.ui.console.entries().back().unwrap().plain();
    assert!(
        said.starts_with("[Info] pick: selected monster 'imp' (UUID "),
        "{said}"
    );
    // Up into the sky with the console shut: the pick ends.
    a.ui.console_overlay = false;
    cam.pitch = 1.5;
    a.play_cam = Some(cam);
    a.console_pick_at(rect.center(), rect);
    assert!(a.console_pick.is_none());
}

/// `pick`'s words wait for the console to close, then happen in order.
#[test]
fn a_picked_objects_words_happen_when_the_console_closes() {
    let mut a = app_with("pickverbs", IMP);
    let ObjectRef::Thing(imp) = thing(&a, "imp") else {
        panic!()
    };
    a.toggle_play();
    run(&mut a, "pick");
    a.ui.console_overlay = true;
    assert_eq!(
        run(&mut a, "open"),
        ["[Error] pick: click something first, then type 'open'"]
    );
    let door = thing(&a, "door1");
    a.console_pick.as_mut().unwrap().selected = Some(door);
    assert_eq!(a.pick_kind(door), "door");
    assert_eq!(
        run(&mut a, "freeze"),
        ["[Error] pick: a door takes open, close, not 'freeze'"]
    );
    assert_eq!(
        run(&mut a, "clone"),
        ["[Error] pick: a door takes open, close, not 'clone'"]
    );
    assert_eq!(
        run(&mut a, "open"),
        ["[Info] pick: 'open' door1 when the console closes"]
    );
    a.close_console_overlay();
    assert_eq!(
        a.ui.console.entries().back().unwrap().plain(),
        "[Info] pick: open 'door1'"
    );
    assert!(a.console_pick.is_none());
    // `kill` is the pick's while one is on, never `delete`.
    let monster = ObjectRef::Thing(imp);
    run(&mut a, "pick");
    a.ui.console_overlay = true;
    a.console_pick.as_mut().unwrap().selected = Some(monster);
    let things = a.ed.world.things.len();
    run(&mut a, "kill");
    let dead = |a: &App| {
        a.record_of(monster)
            .unwrap()
            .get("dead")
            .is_some_and(Value::truthy)
    };
    assert!(!dead(&a), "not before the console closes");
    a.close_console_overlay();
    assert!(dead(&a) && a.ed.world.things.len() == things);
    run(&mut a, "pick");
    a.ui.console_overlay = true;
    a.console_pick.as_mut().unwrap().selected = Some(monster);
    run(&mut a, "unkill");
    a.close_console_overlay();
    assert!(!dead(&a));
    // A copy beside it, for this Play; and where it stands kept in the map.
    run(&mut a, "pick");
    a.ui.console_overlay = true;
    a.console_pick.as_mut().unwrap().selected = Some(monster);
    run(&mut a, "clone");
    a.close_console_overlay();
    let said = a.ui.console.entries().back().unwrap().plain();
    assert!(
        said.starts_with("[Info] pick: cloned 'imp' as 'imp (copy)' (UUID "),
        "{said}"
    );
    let ObjectRef::Thing(copy) = thing(&a, "imp (copy)") else {
        panic!()
    };
    let at = |a: &App, h| a.ed.world.things.pos[a.ed.world.things.row(h).unwrap()];
    assert_eq!(at(&a, copy).x, at(&a, imp).x + 32.0);
    assert_eq!(a.ed.world.things.len(), things + 1);
    // Stop drops a pick and what it holds.
    run(&mut a, "pick");
    a.console_pick.as_mut().unwrap().selected = Some(monster);
    run(&mut a, "kill");
    a.toggle_play();
    assert!(a.console_pick.is_none() && !dead(&a));
}

/// A level that is chosen says so on a card under Renderer, once.
#[test]
fn a_chosen_quality_is_a_toast() {
    use fio_app::console::{Entry, ToastLevel};
    use fio_app::quality::Quality;
    let mut a = app("renderer_toast");
    a.choose_quality(Some(Quality::High));
    a.choose_quality(Some(Quality::High));
    let cards: Vec<_> =
        a.ui.console
            .entries()
            .iter()
            .filter(|e| matches!(e, Entry::Toast { .. }))
            .collect();
    let [Entry::Toast {
        level,
        text,
        category,
        ..
    }] = cards[..]
    else {
        panic!("one card: {cards:?}")
    };
    assert_eq!(
        (*level, text.as_str(), category.as_deref()),
        (ToastLevel::Success, "Quality: High", Some("Renderer"))
    );
}

/// The console's main purpose: Play's I/O, from the first output on.
#[test]
fn play_tells_the_console_what_set_off_what() {
    let mut a = app("io-lines");
    run(&mut a, "connect start OnPlayerSpawn lamp TurnOn");
    run(&mut a, "connect lamp OnTurnedOff lamp2 TurnOff");
    a.toggle_play();
    a.run_map_commands();
    let io = |a: &App| {
        let lines = a.ui.console.entries().iter();
        lines
            .filter_map(|e| {
                matches!(e, Entry::Log { category, .. } if category == "IO").then(|| e.plain())
            })
            .collect::<Vec<_>>()
    };
    let said = io(&a);
    assert!(
        said.iter()
            .any(|l| l.contains("start.OnPlayerSpawn -> lamp.TurnOn")),
        "{said:#?}"
    );
    run(&mut a, "fire lamp TurnOff");
    a.run_map_commands();
    let said = io(&a);
    assert!(
        said.iter()
            .any(|l| l.contains("lamp.OnTurnedOff -> lamp2.TurnOff")),
        "{said:#?}"
    );
}

/// The bottom bar has no message line: what was done goes to the console,
/// once, and a failure brings it to the front.
#[test]
fn what_was_done_is_told_by_the_console() {
    let mut a = app("told");
    a.ui.console_tab = false;
    let say = |a: &mut App, said: &str| {
        a.ui.status = said.into();
        a.report_status();
        (
            a.ui.console.entries().back().map(|e| e.plain()),
            a.ui.console.mark(),
            a.ui.console_tab,
        )
    };
    let (line, mark, front) = say(&mut a, "Copied 3");
    assert_eq!((line.as_deref(), front), (Some("[Info] Copied 3"), false));
    // Every frame of a drag: one message. Done again later: another.
    assert_eq!(say(&mut a, "Copied 3").1, mark);
    a.report_status();
    assert_eq!(say(&mut a, "Copied 3").1, mark + 1);
    // Told by whoever did it already.
    a.log("Error", "Bad name");
    assert_eq!(say(&mut a, "Bad name").1, mark + 2);
    let (line, _, front) = say(&mut a, "Save failed: disk full");
    assert_eq!(
        (line.as_deref(), front),
        (Some("Save failed: disk full"), true)
    );
    // A command answers for itself.
    let shades = |a: &App| a.scene.graphics.on(fio_app::graphics::Knob::PlayerShadows);
    assert!(!shades(&a));
    assert_eq!(
        run(&mut a, "playershadows"),
        ["[Info] Player shadows set to ON"]
    );
    assert!(shades(&a));
    run(&mut a, "playershadows 0");
    assert!(!shades(&a));
    run(&mut a, "reflections");
    let mark = a.ui.console.mark();
    a.report_status();
    assert_eq!(a.ui.console.mark(), mark);
}

const GUARD: &str = r#",
    {"type": "monster", "pos": [900, 96, 0], "properties": {"name": "guard", "id": "t-guard", "health": 100, "team": "1", "wake_on_sight": false, "triggered": true, "non_hostile": true}},
    {"type": "logic_command", "pos": [0, 0, 0], "properties": {"type": "logic_command", "name": "cmd", "id": "t-cmd"}},
    {"type": "path_node", "pos": [1200, 96, 0], "properties": {"name": "post", "id": "t-post"}, "io_connections": [{"output": "OnMonsterArrived", "target": "lamp", "input": "TurnOff", "parameter": "", "delay": 0.0, "fire_once": false}]}"#;

/// An object by its UUID as by its name, and a number stays one.
#[test]
fn setprop_takes_a_uuid_and_keeps_numbers() {
    let mut a = app_with("setprop-uuid", GUARD);
    assert_eq!(
        run(&mut a, "setprop t-guard health 40"),
        ["[Info] Set t-guard.health = 40"]
    );
    assert_eq!(props(&a, "guard").get("health"), Some(&Value::Int(40)));
    run(&mut a, "setprop lamp intensity 2");
    assert_eq!(
        props(&a, "lamp").get("intensity").and_then(Value::as_f64),
        Some(2.0)
    );
    // Text that looks like a number stays text, and so does a new property.
    run(&mut a, "setprop guard team 2");
    assert_eq!(
        props(&a, "guard").get("team"),
        Some(&Value::Str("2".into()))
    );
    assert_eq!(
        run(&mut a, "getprop t-guard health"),
        ["[Info] t-guard.health = 40"]
    );
    undo(&mut a);
    undo(&mut a);
    undo(&mut a);
    assert_eq!(props(&a, "guard").get("health"), Some(&Value::Int(100)));
}

/// `setpos` moves anything there is, to a spot or to where something is;
/// Stop puts it back.
#[test]
fn setpos_moves_any_entity() {
    let mut a = app_with("setpos-any", GUARD);
    let before = level(&a);
    a.toggle_play();
    let at = |a: &App, n: &str| {
        let ObjectRef::Thing(h) = thing(a, n) else {
            panic!()
        };
        a.ed.world.things.pos[a.ed.world.things.row(h).unwrap()].to_array()
    };
    run(&mut a, "setpos guard 10 200 30");
    assert_eq!(at(&a, "guard"), [10.0, 200.0, 30.0]);
    run(&mut a, "setpos t-guard post");
    assert_eq!(at(&a, "guard"), [1200.0, 96.0, 0.0]);
    assert_eq!(
        run(&mut a, "setpos !player lamp2"),
        ["[Info] Player teleported to [0.0, 100.0, 50.0]"]
    );
    assert_eq!(
        a.session.as_ref().unwrap().players.body.pos.to_array(),
        [0.0, 100.0, 50.0]
    );
    run(&mut a, "setpos 1 2 3");
    assert_eq!(
        a.session.as_ref().unwrap().players.body.pos.to_array(),
        [1.0, 2.0, 3.0]
    );
    assert!(run(&mut a, "setpos guard nowhere")[0].contains("is no place"));
    assert!(run(&mut a, "setpos wall 1 2 3")[0].contains("is a brush"));
    a.toggle_play();
    assert_eq!(level(&a), before);
}

/// `walkto` wakes a monster and walks it there; it tells the PathNode.
#[test]
fn walkto_sends_a_monster() {
    let mut a = app_with("walkto", GUARD);
    a.ed.world.brushes.len();
    let before = level(&a);
    a.toggle_play();
    let at = |a: &App| {
        let ObjectRef::Thing(h) = thing(a, "guard") else {
            panic!()
        };
        a.ed.world.things.pos[a.ed.world.things.row(h).unwrap()].to_array()
    };
    let ticks = |a: &mut App, n: usize| {
        for _ in 0..n {
            let s = a.session.as_mut().unwrap();
            s.step(&mut a.ed.world, &Default::default());
            s.step_monster_ai(&mut a.ed.world);
        }
    };
    let off = |a: &App| {
        props(a, "lamp")
            .get("state")
            .is_some_and(|v| v.as_str() == Some("off"))
    };
    ticks(&mut a, 60);
    assert_eq!(at(&a)[0], 900.0, "nobody told it to go");
    assert_eq!(
        run(&mut a, "walkto guard post"),
        ["[Info] 'guard' walks to post"]
    );
    ticks(&mut a, 30);
    let part = at(&a)[0];
    assert!(part > 910.0 && part < 1170.0, "{part}");
    run(&mut a, "walkto guard");
    ticks(&mut a, 30);
    assert_eq!(at(&a)[0], part, "told to stay");
    assert!(!off(&a));
    run(&mut a, "walkto t-guard t-post");
    ticks(&mut a, 600);
    assert!((at(&a)[0] - 1200.0).abs() <= 24.0, "{:?}", at(&a));
    assert!(props(&a, "guard").get("walk_to").is_none(), "there");
    assert!(off(&a), "OnMonsterArrived");
    run(&mut a, "walkto guard 1000 96 200");
    ticks(&mut a, 600);
    assert!(
        (at(&a)[0] - 1000.0).hypot(at(&a)[2] - 200.0) <= 24.0,
        "{:?}",
        at(&a)
    );
    assert!(run(&mut a, "walkto lamp post")[0].contains("not a Monster"));
    a.toggle_play();
    assert_eq!(level(&a), before);
}

/// `!activator` in a LogicCommand's command is whoever began the chain.
#[test]
fn a_maps_command_knows_who_set_it_off() {
    let mut a = app_with("activator", GUARD);
    run(
        &mut a,
        "connect guard OnHurt cmd RunCommand 0 setprop !activator team 3",
    );
    run(
        &mut a,
        "connect start OnPlayerSpawn cmd RunCommand 0 setpos !activator post",
    );
    a.toggle_play();
    a.run_map_commands();
    assert_eq!(a.session.as_ref().unwrap().players.body.pos.x, 1200.0);
    let ObjectRef::Thing(h) = thing(&a, "guard") else {
        panic!()
    };
    a.session
        .as_mut()
        .unwrap()
        .fire_thing_output(&mut a.ed.world, h, "OnHurt");
    a.run_map_commands();
    assert_eq!(
        props(&a, "guard").get("team"),
        Some(&Value::Str("3".into()))
    );
}

/// Nor is it the pickup that set off what its `OnCollected` does, but whoever
/// collected it, however much later.
#[test]
fn a_map_knows_who_took_a_pickup() {
    let pickup = r#",
    {"type": "prop_physics", "pos": [500, 20, 500], "properties": {"name": "taken", "id": "t-taken", "collect_enabled": true, "collect_type": "health", "collect_value": 5}}"#;
    let mut a = app_with("taker", &format!("{GUARD}{pickup}"));
    for (what, wait) in [("speed !activator 1.5", 0), ("setpos !activator post", 1)] {
        let wire = format!("connect taken OnCollected cmd RunCommand {wait} {what}");
        run(&mut a, &wire);
    }
    a.toggle_play();
    a.session.as_mut().unwrap().players.vitals.health = 40.0;
    run(&mut a, "fire taken Collect");
    for _ in 0..90 {
        a.session
            .as_mut()
            .unwrap()
            .step(&mut a.ed.world, &Default::default());
        a.run_map_commands();
    }
    let s = a.session.as_ref().unwrap();
    assert_eq!(
        (s.players.vitals.health, s.players.body.pos.x),
        (45.0, 1200.0)
    );
    let says = |text: &str| {
        a.ui.console
            .entries()
            .iter()
            .any(|e| e.plain().contains(text))
    };
    assert!(says("Speed of !player: 1.5") && !says("[Error]"));
}

const CROWD: &str = r#",
    {"type": "monster", "pos": [900, 96, 0], "properties": {"type": "monster", "name": "m1", "id": "t-m1", "health": 60, "angle": 10.0, "triggered": true, "tag_colour": "red", "limited_ammo": true, "ammo": 5, "inventory_enabled": true}, "io_connections": [{"output": "OnDeath", "target": "lamp", "input": "TurnOff", "parameter": "", "delay": 0.0, "fire_once": false}]},
    {"type": "monster", "pos": [900, 96, 300], "properties": {"type": "monster", "name": "m2", "id": "t-m2", "health": 60, "triggered": true}},
    {"type": "monster", "pos": [900, 96, 600], "properties": {"type": "monster", "name": "m3", "id": "t-m3", "health": 0, "dead": true}},
    {"type": "prop_physics", "pos": [600, 20, 600], "properties": {"type": "prop_physics", "name": "box", "id": "t-box", "rotation": [5.0, 90.0, 0.0]}}"#;

fn number(a: &App, name: &str, key: &str) -> f64 {
    props(a, name).get(key).and_then(Value::as_f64).unwrap()
}

#[test]
fn give_hands_things_to_the_player_and_to_monsters() {
    let mut a = app_with("give", CROWD);
    assert!(run(&mut a, "give !player health")[0].contains("Play"));
    a.toggle_play();
    a.session.as_mut().unwrap().players.vitals.health = 40.0;
    assert_eq!(
        run(&mut a, "give !player health"),
        ["[Info] Gave !player health 25"]
    );
    run(&mut a, "give !player armour 30");
    run(&mut a, "give !player ammo 7");
    let ammo = a.session.as_ref().unwrap().players.arms.ammo;
    run(&mut a, "give !player ammo 7");
    assert_eq!(
        run(&mut a, "give !player key Red Door"),
        ["[Info] Gave !player key Red Door"]
    );
    assert_eq!(
        run(&mut a, "give !player gun2"),
        ["[Info] Gave !player gun2"]
    );
    {
        let p = &a.session.as_ref().unwrap().players;
        assert_eq!((p.vitals.health, p.vitals.armor), (65.0, 30.0));
        assert_eq!(ammo + 7, 14);
        assert!(p.keys.contains("Red Door"));
        assert!(p.arms.weapons[1]);
    }
    run(&mut a, "monster_kill m3");
    run(&mut a, "give !player health 900");
    assert_eq!(
        a.session.as_ref().unwrap().players.vitals.health,
        100.0,
        "no more than full"
    );
    for bad in [
        "give !player sword",
        "give !player2 health",
        "give !player health -5",
        "give nobody ammo",
        "give m2 gold",
        "give m2 ammo",
        "give m3 health",
        "give lamp health",
        "give !player",
    ] {
        assert!(run(&mut a, bad)[0].starts_with("[Error]"), "{bad}");
    }
    run(&mut a, "hurt m1 20");
    run(&mut a, "give m1 health 5");
    assert_eq!(number(&a, "m1", "health"), 45.0);
    run(&mut a, "give m1 gold 5");
    run(&mut a, "give t-m1 key Red Door");
    let carried = |n: &str| fio_ai::inventory::count(props(&a, "m1"), n);
    assert_eq!((carried("gold"), carried("Red Door")), (5, 1));
}

/// `by` names who did it: `{value}` in OnDeath and OnDamaged, and whom the
/// hurt one turns on.
#[test]
fn hurt_may_say_who_did_it() {
    let cmd = r#"{"type": "logic_command", "pos": [0, 0, 0], "properties": {"type": "logic_command", "name": "cmd", "id": "t-cmd"}}"#;
    let mut a = app_with("hurt_by", &format!("{CROWD},\n    {cmd}"));
    run(
        &mut a,
        "connect m1 OnDeath cmd RunCommand 0 setprop lamp said {value}",
    );
    a.toggle_play();
    for (bad, why) in [
        ("hurt m1 5 by nobody", "no 'nobody'"),
        ("hurt m1 5 by !player7", "no '!player7'"),
        ("hurt m1 5 by !activator", "no '!activator'"),
        ("hurt m1 5 by", "Usage"),
        ("hurt m1 5 from m2", "Usage"),
        ("hurt m1 5 by m2 with a spoon", "melee"),
        ("hurt m1 5 with spoon", "melee"),
    ] {
        let said = run(&mut a, bad);
        assert!(
            said[0].starts_with("[Error]") && said[0].contains(why),
            "{bad}: {said:?}"
        );
        assert_eq!(number(&a, "m1", "health"), 60.0, "{bad}");
    }
    assert_eq!(
        run(&mut a, "hurt m1 20 by m2 with melee"),
        ["[Info] Hurt 'm1' by 20"]
    );
    assert_eq!(number(&a, "m1", "health"), 40.0);
    assert!(
        props(&a, "m1").get("_aggro_target").is_some(),
        "it turns on m2"
    );
    run(&mut a, "hurt m2 5 by !player");
    assert!(props(&a, "m2").get("_aggro_target").is_none());
    // The player's hurt comes from where they stand.
    run(&mut a, "hurt !player 10 by t-m2 with bullet");
    let s = a.session.as_mut().unwrap();
    s.step(&mut a.ed.world, &Default::default());
    assert_eq!(
        (s.players.vitals.health, s.players.vitals.damage_marks.len()),
        (90.0, 1)
    );
    // The wire knows.
    run(&mut a, "hurt m1 100 by t-m2");
    assert!(props(&a, "m1").get("dead").is_some_and(Value::truthy));
    a.run_map_commands();
    assert!(props(&a, "lamp")
        .get("said")
        .is_some_and(|v| v.as_str() == Some("t-m2")));
}

#[test]
fn hurt_goes_by_the_games_own_rules() {
    let mut a = app_with("hurt", CROWD);
    let before = level(&a);
    a.toggle_play();
    let tick = |a: &mut App| {
        let s = a.session.as_mut().unwrap();
        s.step(&mut a.ed.world, &Default::default());
    };
    a.session.as_mut().unwrap().players.vitals.armor = 10.0;
    run(&mut a, "hurt !player 30");
    tick(&mut a);
    assert_eq!(
        a.session.as_ref().unwrap().players.vitals.health,
        80.0,
        "the armour takes its part"
    );
    run(&mut a, "hurt !player -5");
    assert_eq!(a.session.as_ref().unwrap().players.vitals.health, 85.0);
    run(&mut a, "god");
    run(&mut a, "hurt !player 500");
    tick(&mut a);
    assert_eq!(a.session.as_ref().unwrap().players.vitals.health, 85.0);
    let off = |a: &App| {
        props(a, "lamp")
            .get("state")
            .is_some_and(|v| v.as_str() == Some("off"))
    };
    run(&mut a, "hurt m1 59");
    assert!(!off(&a) && number(&a, "m1", "health") == 1.0);
    run(&mut a, "hurt m1 5");
    assert!(props(&a, "m1").get("dead").is_some_and(Value::truthy));
    assert!(off(&a), "OnDeath");
    for bad in [
        "hurt m1 5",
        "hurt lamp 5",
        "hurt box 5",
        "hurt m2 0",
        "hurt m2 nan",
        "hurt m2 lots",
        "hurt m2",
        "hurt wall 5",
    ] {
        assert!(run(&mut a, bad)[0].starts_with("[Error]"), "{bad}");
    }
    run(&mut a, "hurt m2 1e300");
    a.toggle_play();
    assert_eq!(level(&a), before);
}

#[test]
fn angle_turns_to_the_right() {
    let mut a = app_with("angle", CROWD);
    let before = level(&a);
    a.toggle_play();
    let facing = |a: &App| {
        let t = a.session.as_ref().unwrap().players.body.angle;
        [t.sin(), t.cos()]
    };
    let was = facing(&a);
    assert_eq!(
        run(&mut a, "angle 180"),
        ["[Info] Turned !player by 180 degrees"]
    );
    let now = facing(&a);
    assert!((was[0] + now[0]).abs() < 1e-9 && (was[1] + now[1]).abs() < 1e-9);
    run(&mut a, "angle -90");
    run(&mut a, "angle !player -90");
    let now = facing(&a);
    assert!((was[0] - now[0]).abs() < 1e-9 && (was[1] - now[1]).abs() < 1e-9);
    // To the right of +Z (0) is -X (270).
    run(&mut a, "angle m1 90");
    assert_eq!(number(&a, "m1", "angle"), 280.0);
    run(&mut a, "angle box 30");
    let turn: Vec<f64> = props(&a, "box")
        .get("rotation")
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_f64)
        .collect();
    assert_eq!(turn, [5.0, 60.0, 0.0]);
    // Or to face somebody: a name, a UUID or the player.
    run(&mut a, "setpos 900 96 -100");
    assert_eq!(run(&mut a, "angle t-m1"), ["[Info] !player faces t-m1"]);
    let now = facing(&a);
    assert!(now[0].abs() < 1e-9 && now[1] > 0.999, "{now:?}");
    run(&mut a, "angle m1 !player");
    assert_eq!(number(&a, "m1", "angle"), 180.0);
    run(&mut a, "angle m1 m2");
    assert_eq!(number(&a, "m1", "angle"), 0.0);
    // Where the player looks as the start is turned: the same way.
    run(&mut a, "angle start m2");
    let start = fio_sim::session::game_angle(number(&a, "start", "angle"));
    run(&mut a, "setpos !player start");
    run(&mut a, "angle m2");
    let now = facing(&a);
    assert!((start.sin() - now[0]).abs() < 1e-6 && (start.cos() - now[1]).abs() < 1e-6);
    for bad in [
        "angle",
        "angle lamp 5",
        "angle wall 5",
        "angle m1 left",
        "angle inf",
        "angle nobody 5",
    ] {
        assert!(run(&mut a, bad)[0].starts_with("[Error]"), "{bad}");
    }
    a.toggle_play();
    assert_eq!(level(&a), before);
}

#[test]
fn each_runs_a_command_on_every_one() {
    let mut a = app_with("each", CROWD);
    let before = level(&a);
    assert_eq!(
        run(&mut a, "each monster setprop team 2"),
        ["[Info] each: setprop on 3 'monster'"]
    );
    for m in ["m1", "m2", "m3"] {
        assert_eq!(props(&a, m).get("team"), Some(&Value::Str("2".into())));
    }
    undo(&mut a);
    assert_eq!(level(&a), before, "one step");
    run(&mut a, "each red tint 1 2 3");
    assert!(props(&a, "m1").get("tint").is_some() && props(&a, "m2").get("tint").is_none());
    run(&mut a, "each red tint clear");
    assert!(props(&a, "m1").get("tint").is_none());
    assert_eq!(run(&mut a, "each light getprop name").len(), 2);
    assert_eq!(
        run(&mut a, "each unicorn hide"),
        ["[Info] each: there is no 'unicorn'"]
    );
    for bad in [
        "each",
        "each monster",
        "each monster delete",
        "each monster each light hide",
        "each monster quit",
    ] {
        assert!(run(&mut a, bad)[0].starts_with("[Error]"), "{bad}");
    }
    a.toggle_play();
    run(&mut a, "monster_kill m3");
    let said = run(&mut a, "each monster hurt 10");
    assert_eq!(said.len(), 2, "{said:?}");
    assert_eq!(said[1], "[Info] each: hurt on 3 'monster', 1 could not");
    assert_eq!(
        (number(&a, "m1", "health"), number(&a, "m2", "health")),
        (50.0, 50.0)
    );
    // Who did it goes along to each.
    run(&mut a, "each monster hurt 5 by t-m2 with melee");
    assert_eq!(
        (number(&a, "m1", "health"), number(&a, "m2", "health")),
        (45.0, 45.0)
    );
    assert!(props(&a, "m1").get("_aggro_target").is_some());
    run(&mut a, "each player hurt 10");
    let s = a.session.as_mut().unwrap();
    s.step(&mut a.ed.world, &Default::default());
    assert_eq!(s.players.vitals.health, 90.0);
    run(&mut a, "each monster setpos 1 2 3");
    let ObjectRef::Thing(h) = thing(&a, "m2") else {
        panic!()
    };
    assert_eq!(
        a.ed.world.things.pos[a.ed.world.things.row(h).unwrap()].to_array(),
        [1.0, 2.0, 3.0]
    );
}

#[test]
fn take_never_takes_more_than_there_is() {
    let mut a = app_with("take", CROWD);
    let before = level(&a);
    a.toggle_play();
    for c in [
        "give !player ammo 30",
        "give !player armour 40",
        "give !player key Red Door",
        "give !player gun1",
        "give !player gun2",
    ] {
        run(&mut a, c);
    }
    let ammo = a.session.as_ref().unwrap().players.arms.ammo;
    assert_eq!(
        run(&mut a, "take !player ammo 10"),
        ["[Info] Took ammo 10 from !player"]
    );
    run(&mut a, "take !player armour");
    run(&mut a, "take !player key Red Door");
    run(&mut a, "take !player gun2");
    {
        let p = &a.session.as_ref().unwrap().players;
        assert_eq!((p.arms.ammo, p.vitals.armor), (ammo - 10, 15.0));
        assert!(p.keys.is_empty() && !p.arms.weapons[1]);
        assert_eq!(p.arms.active, Some(0), "the next one comes to hand");
    }
    for bad in [
        "take !player ammo 9999",
        "take !player gun2",
        "take !player key Red Door",
        "take !player health",
        "take !player ammo 0",
        "take !player sword",
        "take !player2 ammo",
        "take m2 gold",
        "take m2 ammo",
        "take lamp gold",
        "take !player",
    ] {
        assert!(run(&mut a, bad)[0].starts_with("[Error]"), "{bad}");
    }
    assert_eq!(a.session.as_ref().unwrap().players.arms.ammo, ammo - 10);
    run(&mut a, "give !player armour 5");
    run(&mut a, "take !player ammo all");
    assert_eq!(a.session.as_ref().unwrap().players.arms.ammo, 0);
    run(&mut a, "take !player all");
    let p = &a.session.as_ref().unwrap().players;
    assert_eq!(
        (p.arms.active, p.arms.weapons, p.vitals.armor),
        (None, [false; 5], 0.0)
    );
    let carried = |a: &App, n: &str| fio_ai::inventory::count(props(a, "m1"), n);
    run(&mut a, "give m1 gold 5");
    run(&mut a, "take m1 gold 2");
    assert!(run(&mut a, "take m1 gold 4")[0].starts_with("[Error]"));
    assert_eq!((carried(&a, "gold"), carried(&a, "ammo")), (3, 5));
    run(&mut a, "take m1 ammo 2");
    assert_eq!(carried(&a, "ammo"), 3);
    run(&mut a, "take m1 all");
    assert_eq!((carried(&a, "gold"), carried(&a, "ammo")), (0, 0));
    a.toggle_play();
    assert_eq!(level(&a), before);
}

#[test]
fn push_adds_speed() {
    let mut a = app_with("push", CROWD);
    let before = level(&a);
    a.toggle_play();
    let speed = |a: &App| {
        let v = a.session.as_ref().unwrap().players.body.velocity;
        [v.x as f64, v.y as f64, v.z as f64]
    };
    let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-3);
    let still =
        |a: &mut App| a.session.as_mut().unwrap().players.body.velocity = fio_math::Vec3::ZERO;
    run(&mut a, "setpos 900 96 -100");
    run(&mut a, "angle m1");
    // Facing +Z, the right hand is towards -X.
    for (way, v) in [
        ("up", [0.0, 300.0, 0.0]),
        ("down", [0.0, -300.0, 0.0]),
        ("forward", [0.0, 0.0, 300.0]),
        ("back", [0.0, 0.0, -300.0]),
        ("left", [300.0, 0.0, 0.0]),
        ("right", [-300.0, 0.0, 0.0]),
        ("t-m2", [0.0, 0.0, 300.0]),
        ("900 96 -200", [0.0, 0.0, -300.0]),
    ] {
        still(&mut a);
        run(&mut a, &format!("push !player {way} 300"));
        assert!(near(speed(&a), v), "{way}: {:?}", speed(&a));
    }
    still(&mut a);
    run(&mut a, "push !player m2 -300");
    assert!(near(speed(&a), [0.0, 0.0, -300.0]), "away");
    run(&mut a, "push !player down 200");
    run(&mut a, "push !player up 1e9");
    assert_eq!(
        speed(&a)[1],
        5000.0,
        "not still falling, and at most so much"
    );
    still(&mut a);
    let step = |a: &mut App| {
        let s = a.session.as_mut().unwrap();
        s.step(&mut a.ed.world, &Default::default());
        s.step_monster_ai(&mut a.ed.world);
    };
    let at = |a: &App, n: &str| match find_object(&a.ed.world, n) {
        Some(ObjectRef::Thing(h)) => {
            a.ed.world.things.pos[a.ed.world.things.row(h).unwrap()].to_array()
        }
        _ => panic!("{n}"),
    };
    let (m, b) = (at(&a, "m1"), at(&a, "box"));
    assert!(run(&mut a, "push m1 up 300")[0].starts_with("[Error]"));
    run(&mut a, "push m1 m2 -300");
    run(&mut a, "push box 900 20 600 400");
    for _ in 0..12 {
        step(&mut a);
    }
    assert!(at(&a, "m1")[2] < m[2] - 5.0, "{:?}", at(&a, "m1"));
    assert!(at(&a, "box")[0] > b[0] + 5.0, "{:?}", at(&a, "box"));
    run(&mut a, "monster_kill m3");
    for bad in [
        "push",
        "push m1",
        "push m1 up",
        "push m1 300",
        "push m1 sideways 300",
        "push lamp up 300",
        "push m3 forward 300",
        "push wall up 300",
        "push nobody up 300",
        "push m1 m1 300",
        "push !player up nan",
    ] {
        assert!(run(&mut a, bad)[0].starts_with("[Error]"), "{bad}");
    }
    a.toggle_play();
    assert_eq!(level(&a), before);
}

#[test]
fn respawn_brings_back() {
    let mut a = app_with("respawn", CROWD);
    let before = level(&a);
    a.toggle_play();
    let began = a.session.as_ref().unwrap().players.pos();
    run(&mut a, "give !player gun2");
    run(&mut a, "setpos 900 96 -100");
    run(&mut a, "hurt !player 500");
    for _ in 0..4 {
        let s = a.session.as_mut().unwrap();
        s.step(&mut a.ed.world, &Default::default());
        s.step_monster_ai(&mut a.ed.world);
    }
    assert!(a.session.as_ref().unwrap().players.dead());
    assert_eq!(run(&mut a, "respawn !player"), ["[Info] Respawned !player"]);
    {
        let p = &a.session.as_ref().unwrap().players;
        assert!(!p.dead() && p.vitals.health == 100.0 && p.arms.weapons[1]);
        assert_eq!(p.pos(), began);
    }
    for _ in 0..4 {
        let s = a.session.as_mut().unwrap();
        s.step(&mut a.ed.world, &Default::default());
        s.step_monster_ai(&mut a.ed.world);
    }
    assert!(
        !a.session.as_ref().unwrap().players.dead(),
        "it stays alive"
    );
    run(&mut a, "angle start 90");
    let start = fio_sim::session::game_angle(number(&a, "start", "angle"));
    run(&mut a, "respawn !player start");
    let now = a.session.as_ref().unwrap().players.body.angle;
    assert!((now.sin() - start.sin()).abs() < 1e-9 && (now.cos() - start.cos()).abs() < 1e-9);
    let at = |a: &App, n: &str| match find_object(&a.ed.world, n) {
        Some(ObjectRef::Thing(h)) => {
            a.ed.world.things.pos[a.ed.world.things.row(h).unwrap()].to_array()
        }
        _ => panic!("{n}"),
    };
    let was = at(&a, "m1");
    run(&mut a, "take m1 ammo 5");
    run(&mut a, "setpos m1 m2");
    run(&mut a, "hurt m1 500");
    run(&mut a, "respawn m1");
    assert!(!props(&a, "m1").get("dead").is_some_and(Value::truthy));
    assert_eq!(
        (number(&a, "m1", "health"), number(&a, "m1", "ammo")),
        (60.0, 5.0)
    );
    assert_eq!(at(&a, "m1"), was);
    run(&mut a, "setpos box m2");
    assert_eq!(run(&mut a, "respawn box"), ["[Info] Respawned 'box'"]);
    assert_eq!(at(&a, "box"), [600.0, 20.0, 600.0]);
    run(&mut a, "respawn box 600 50 500");
    assert_eq!(at(&a, "box"), [600.0, 50.0, 500.0]);
    for bad in [
        "respawn",
        "respawn lamp",
        "respawn wall",
        "respawn nobody",
        "respawn !player2",
        "respawn m1 nowhere",
    ] {
        assert!(run(&mut a, bad)[0].starts_with("[Error]"), "{bad}");
    }
    a.toggle_play();
    assert_eq!(level(&a), before);
}

#[test]
fn clone_makes_another_as_it_began() {
    let mut a = app_with("clone", CROWD);
    let before = level(&a);
    a.toggle_play();
    run(&mut a, "hide m1");
    run(&mut a, "hurt m1 20");
    let said = run(&mut a, "clone m1 900 96 -300");
    assert!(
        said[0].starts_with("[Info] Cloned 'm1' as 'm1 (copy)' (UUID "),
        "{said:?}"
    );
    let copy = props(&a, "m1 (copy)").clone();
    assert_eq!(copy.get("health").and_then(Value::as_f64), Some(60.0));
    assert!(!copy.get("hidden").is_some_and(Value::truthy));
    let id = copy.get("id").and_then(Value::as_str).unwrap().to_string();
    assert_ne!(id, "t-m1");
    // It is a monster like any other, wires and all.
    let off = |a: &App| {
        props(a, "lamp")
            .get("state")
            .is_some_and(|v| v.as_str() == Some("off"))
    };
    run(&mut a, &format!("hurt {id} 500"));
    assert!(off(&a), "its own OnDeath");
    run(&mut a, &format!("respawn {id}"));
    assert_eq!(number(&a, "m1 (copy)", "health"), 60.0);
    assert!(run(&mut a, "clone wall")[0].contains("editor"));
    run(&mut a, "clone box");
    let s = a.session.as_mut().unwrap();
    s.step(&mut a.ed.world, &Default::default());
    assert!(run(&mut a, "push t-box up 100")[0].starts_with("[Info]"));
    let id = props(&a, "box (copy)")
        .get("id")
        .and_then(Value::as_str)
        .unwrap()
        .to_string();
    assert!(
        run(&mut a, &format!("push {id} up 100"))[0].starts_with("[Info]"),
        "it has a body"
    );
    for bad in ["clone", "clone wall", "clone nobody", "clone m1 nowhere"] {
        assert!(run(&mut a, bad)[0].starts_with("[Error]"), "{bad}");
    }
    a.toggle_play();
    assert_eq!(level(&a), before);
}

#[test]
fn clone_in_the_editor_is_its_own_clone() {
    let mut a = app_with("clone-ed", CROWD);
    let before = level(&a);
    let said = run(&mut a, "clone wall 640 32 -640");
    assert!(
        said[0].starts_with("[Info] Cloned 'wall' as 'wall (copy)' (UUID "),
        "{said:?}"
    );
    let o = find_object(&a.ed.world, "wall (copy)").unwrap();
    assert_eq!(a.ed.position_of(o), Some([640.0, 32.0, -640.0]));
    undo(&mut a);
    assert_eq!(level(&a), before, "one step");
    run(&mut a, "each monster clone");
    assert_ne!(props(&a, "m2 (copy)").get("id"), props(&a, "m2").get("id"));
    undo(&mut a);
    assert_eq!(level(&a), before, "one step");
    run(&mut a, "respawn m3");
    assert_eq!(number(&a, "m3", "health"), 100.0);
    assert!(!props(&a, "m3").get("dead").is_some_and(Value::truthy));
    assert!(run(&mut a, "respawn !player")[0].contains("Play"));
}

#[test]
fn the_old_names_of_respawn_leave_it_where_it_fell() {
    let mut a = app_with("revive", CROWD);
    a.toggle_play();
    let at = |a: &App| {
        a.ed.position_of(find_object(&a.ed.world, "m1").unwrap())
            .unwrap()
    };
    run(&mut a, "setpos m1 900 96 77");
    run(&mut a, "hurt m1 500");
    run(&mut a, "monster_revive m1");
    assert_eq!(
        (number(&a, "m1", "health"), at(&a)),
        (60.0, [900.0, 96.0, 77.0])
    );
    run(&mut a, "monster_kill m2");
    run(&mut a, "monster_revive_all");
    for m in ["m1", "m2", "m3"] {
        assert!(
            !props(&a, m).get("dead").is_some_and(Value::truthy) && number(&a, m, "health") > 0.0,
            "{m}"
        );
    }
    assert_eq!(at(&a), [900.0, 96.0, 77.0]);
}

#[test]
fn speed_multiplies() {
    let mut a = app_with("speed", CROWD);
    let before = level(&a);
    a.toggle_play();
    let ticks = |a: &mut App| {
        let s = a.session.as_mut().unwrap();
        (0..12)
            .map(|_| s.run(&mut a.ed.world, 1.0 / 60.0 + 1e-9))
            .sum::<u32>()
    };
    assert_eq!(ticks(&mut a), 12);
    run(&mut a, "speed world 0.5");
    assert_eq!(ticks(&mut a), 6);
    run(&mut a, "speed world 2");
    assert_eq!(ticks(&mut a), 24);
    assert_eq!(
        run(&mut a, "speed world 0"),
        ["[Info] Speed of world: 0.05"]
    );
    run(&mut a, "speed world 1");
    // How far a monster walks to a place, and the player ahead, in a time.
    let walked = |a: &mut App, times: &str| {
        run(a, &format!("speed m1 {times}"));
        run(a, &format!("speed !player {times}"));
        run(a, "setpos m1 900 96 0");
        run(a, "respawn !player");
        run(a, "walkto m1 900 96 900");
        let s = a.session.as_mut().unwrap();
        let from = s.players.pos();
        let ahead = fio_sim::session::Held {
            forward: true,
            ..Default::default()
        };
        for _ in 0..30 {
            s.advance(&mut a.ed.world, 1.0 / 60.0 + 1e-9, ahead);
        }
        let to = s.players.pos();
        let m =
            a.ed.position_of(find_object(&a.ed.world, "m1").unwrap())
                .unwrap();
        (m[2], (to[0] - from[0]).hypot(to[2] - from[2]))
    };
    let (m, p) = walked(&mut a, "1");
    let (fast_m, fast_p) = walked(&mut a, "2");
    let (no_m, no_p) = walked(&mut a, "0");
    assert!(m > 5.0 && (fast_m / m - 2.0).abs() < 0.1, "{m} {fast_m}");
    assert!(p > 20.0 && (fast_p / p - 2.0).abs() < 0.2, "{p} {fast_p}");
    assert!(no_m.abs() < 1e-6 && no_p < 1e-3, "{no_m} {no_p}");
    for bad in [
        "speed",
        "speed world",
        "speed 2",
        "speed m1 -1",
        "speed m1 fast",
        "speed lamp 2",
        "speed nobody 2",
        "speed sky 2",
        "speed !player2 2",
        "speed world nan",
    ] {
        assert!(run(&mut a, bad)[0].starts_with("[Error]"), "{bad}");
    }
    a.toggle_play();
    assert_eq!(level(&a), before);
}

#[test]
fn sound_and_pause_are_the_games_own() {
    let mut a = app_with("sound", CROWD);
    assert!(run(&mut a, "sound hit.mp3")[0].contains("Play"));
    a.toggle_play();
    let mut heard = Vec::new();
    a.session.as_mut().unwrap().drain_sounds(&mut heard);
    heard.clear();
    run(&mut a, "sound hit.mp3");
    run(&mut a, "sound \"hit.mp3\" m1");
    a.session.as_mut().unwrap().drain_sounds(&mut heard);
    let heard: Vec<_> = heard
        .iter()
        .map(|r| match r {
            fio_sim::sounds::SoundRequest::Play(p) => (p.file.to_string(), p.position, p.radius),
            other => panic!("{other:?}"),
        })
        .collect();
    let file = "assets/sounds/hit.mp3".to_string();
    assert_eq!(
        heard,
        [
            (file.clone(), None, None),
            (file, Some([900.0, 96.0, 0.0]), Some(512.0))
        ]
    );
    for bad in [
        "sound",
        "sound ../x.wav",
        "sound hit",
        "sound hit.mp3 nowhere",
        "pause maybe",
    ] {
        assert!(run(&mut a, bad)[0].starts_with("[Error]"), "{bad}");
    }
    run(&mut a, "pause");
    assert!(a.pause.is_some() && a.world_paused());
    run(&mut a, "pause on");
    assert!(a.pause.is_some());
    run(&mut a, "pause");
    assert!(a.pause.is_none());
}

/// The primary PlayerStart's `radiosity`. No other start is asked.
#[test]
fn a_map_is_loaded_with_its_radiosity() {
    let start = |id: &str, primary: bool, on: &str| {
        format!(
            r#",{{"type":"playerstart","pos":[0,48,0],"properties":{{"name":"{id}","id":"{id}","primary":{primary},"radiosity":{on}}}}}"#
        )
    };
    let sync = |a: &mut App| {
        a.scene.sync(&mut a.ed.world, &[]);
        a.scene.sync_radiosity(&a.ed.world);
        a.scene.radiosity()
    };
    let map = |tag: &str, first: &str, other: &str| {
        let starts = start("s-1", true, first) + &start("s-2", false, other);
        app_with(tag, &starts)
    };
    let mut a = map("rad-off", "false", "true");
    assert!(!sync(&mut a), "only the primary start has a say");
    let mut a = map("rad-on", "true", "false");
    assert!(sync(&mut a));
    // The console's word stands until another map, or another setting.
    run(&mut a, "radiosity 0");
    assert!(!sync(&mut a));
    a.after_load();
    assert!(sync(&mut a), "loaded again");
    // What a map's own command says is for its Play alone.
    a.toggle_play();
    a.hold_view("radiosity 0", |a| a.cmd_radiosity("0"));
    assert!(!a.scene.radiosity());
    a.toggle_play();
    assert!(sync(&mut a));
    let ObjectRef::Thing(h) = thing(&a, "s-1") else {
        panic!("a thing")
    };
    let r = a.ed.world.things.row(h).unwrap();
    let mut p = a.ed.world.things.props[r].clone();
    p.insert("radiosity", fio_json::Value::Bool(false));
    a.ed.set_thing_props(h, "Radiosity", p);
    assert!(!sync(&mut a), "the box unticked");
}

/// The Player Start's picture and the console's words over it.
#[test]
fn the_pictures_commands_go_before_the_maps_own() {
    let mut a = app("picture");
    run(&mut a, "setprop start hd_exposure -0.25");
    run(&mut a, "setprop start hd_ambient 0.3");
    let seen = |a: &mut App| {
        a.sync_scene();
        let l = a.scene.look;
        let ambient = (a.ui.view_distance.uniform().ambient[0] * 100.0).round();
        (l.brightness, l.contrast, l.exposure_ev, ambient)
    };
    let own = (1.0, 1.05, -0.25, 20.0);
    assert_eq!(seen(&mut a), own);
    let simple = " (shows with full lighting only; the view is lit simply)";
    let before = level(&a);
    assert_eq!(
        run(&mut a, "r_exposure"),
        [format!("[Info] Exposure: -0.25 (the map's own){simple}")]
    );
    assert_eq!(run(&mut a, "r_brightness 1.2"), ["[Info] Brightness: 1.20"]);
    // (Held within what the Player Start takes.)
    assert_eq!(
        run(&mut a, "contrast 9"),
        [format!("[Info] Contrast: 2.00{simple}")]
    );
    run(&mut a, "exposure 1.5");
    run(&mut a, "ambient off");
    assert_eq!(seen(&mut a), (1.2, 2.0, 1.5, 0.0));
    assert_eq!(
        run(&mut a, "r_brightness bright"),
        ["[Error] Usage: r_brightness <0 to 3> | default"]
    );
    assert_eq!(
        run(&mut a, "r_exposure nan"),
        ["[Error] Usage: r_exposure <-4 to 4> | default"]
    );
    assert_eq!(
        run(&mut a, "r_brightness off"),
        ["[Info] Brightness: the map's own"]
    );
    for line in ["r_contrast default", "r_exposure default"] {
        run(&mut a, line);
    }
    assert_eq!(
        run(&mut a, "ambient default"),
        ["[Info] Ambient light: [0.20, 0.20, 0.20]"]
    );
    assert_eq!(seen(&mut a), own);
    assert_eq!(level(&a), before, "nothing of it is in the map");
    // The setting itself is an undo step, and is seen at once.
    undo(&mut a);
    assert_eq!(seen(&mut a), (1.0, 1.05, -0.25, 0.0));
}

/// A LogicCommand's word is for its Play.
#[test]
fn a_logic_command_changes_the_exposure_until_play_stops() {
    let cmd = r#",
    {"type": "logic_command", "pos": [0, 0, 0], "properties": {"type": "logic_command", "name": "cmd", "id": "t-cmd", "command": "r_exposure 0.5"}}"#;
    let mut a = app_with("picture-logic", cmd);
    run(&mut a, "setprop start hd_exposure -0.25");
    let seen = |a: &mut App| {
        a.sync_scene();
        a.scene.look.exposure_ev
    };
    for _ in 0..2 {
        a.toggle_play();
        assert_eq!(seen(&mut a), -0.25, "a Play begins with the map's own");
        run(&mut a, "fire cmd RunCommand");
        for _ in 0..3 {
            let s = a.session.as_mut().unwrap();
            s.step(&mut a.ed.world, &Default::default());
            a.run_map_commands();
        }
        assert_eq!(seen(&mut a), 0.5);
        a.toggle_play();
        assert_eq!(seen(&mut a), -0.25);
    }
}

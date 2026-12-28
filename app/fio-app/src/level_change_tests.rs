//! From level to level in Play (`level_change.rs`).

use crate::level_change::To;
use crate::{headless_app, App};
use fio_app::procedural::Params;
use fio_editor::Editor;
use fio_json::Value;
use fio_sim::io_host::LevelChange;
use std::path::PathBuf;

const FIRST: &str = r#"{"brushes": [{"id": "floor", "name": "floor", "pos": [0, -32, 0], "size": [2048, 64, 2048]}],
  "things": [{"type": "playerstart", "pos": [0, 40, 0], "properties": {"name": "start", "id": "s"}}]}"#;
const NEXT: &str = r#"{"brushes": [{"id": "floor", "name": "floor", "pos": [0, -32, 0], "size": [2048, 64, 2048]}],
  "things": [{"type": "playerstart", "pos": [100, 40, 0], "properties": {"name": "front", "id": "s1", "primary": true}},
             {"type": "playerstart", "pos": [-300, 40, 50], "properties": {"name": "back", "id": "s2"}}]}"#;

fn app(tag: &str) -> (App, PathBuf) {
    let dir = std::env::temp_dir().join(format!("fio-level-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("maps")).unwrap();
    std::fs::write(dir.join("maps/first.json"), FIRST).unwrap();
    std::fs::write(dir.join("maps/next.json"), NEXT).unwrap();
    std::fs::write(
        dir.join("maps/bare.json"),
        r#"{"brushes": [], "things": []}"#,
    )
    .unwrap();
    let ed = Editor::open(
        dir.join("maps/first.json"),
        fio_editor::default_registry(None),
        crate::new_context(),
    )
    .unwrap();
    (headless_app(ed, dir.clone()), dir)
}

fn to(map: &str, spawn: &str) -> LevelChange {
    LevelChange {
        target_map: Some(format!("maps/{map}.json")),
        destination_spawn: spawn.into(),
        generate: false,
        generator_params: None,
    }
}

fn at(a: &App) -> [f64; 3] {
    let p = &a.session.as_ref().expect("in Play").players.body.pos;
    [p[0], p[1], p[2]].map(Into::into)
}

#[test]
fn play_goes_on_in_the_next_level_with_the_players_weapons() {
    let (mut a, dir) = app("on");
    a.toggle_play();
    let s = a.session.as_mut().unwrap();
    s.players.arms.weapons = [true, false, true, false, false];
    s.players.arms.active = Some(2);
    s.players.arms.ammo = 17;
    a.follow_level_change(to("next", "back"));
    assert!(a.ed.path.as_ref().unwrap().ends_with("maps/next.json"));
    let p = at(&a);
    assert_eq!((p[0], p[2]), (-300.0, 50.0));
    let arms = &a.session.as_ref().unwrap().players.arms;
    assert_eq!(
        (arms.weapons, arms.active, arms.ammo),
        ([true, false, true, false, false], Some(2), 17)
    );
    // The start named is for that change alone.
    a.toggle_play();
    a.toggle_play();
    assert_eq!(at(&a)[0], 100.0);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_level_that_cannot_be_gone_to_leaves_play_running() {
    let (mut a, dir) = app("no");
    a.toggle_play();
    for (map, spawn, why) in [
        (
            "next",
            "attic",
            "WorldChanger: destination spawn 'attic' was not found in 'next.json'",
        ),
        ("bare", "", "World change: 'bare.json' has no Player Start"),
        ("nowhere", "", "Failed to load world: "),
    ] {
        a.follow_level_change(to(map, spawn));
        assert!(a.session.is_some(), "{map}");
        assert!(a.ed.path.as_ref().unwrap().ends_with("maps/first.json"));
        assert!(a.ui.status.starts_with(why), "{}", a.ui.status);
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn unsaved_edits_are_kept_and_generated_levels_follow_each_other() {
    let (mut a, dir) = app("made");
    a.console_submit("spawn light");
    assert!(a.ed.is_modified());
    a.toggle_play();
    let files = || std::fs::read_dir(dir.join("maps")).unwrap().count();
    let before = files();
    let small = Params {
        world_width: 1024,
        world_height: 1024,
        room_count: 8,
        ..Params::default()
    };
    assert!(a.change_level(To::Generated(small.clone()), "", true));
    assert_eq!(files(), before + 1, "the edits, in an autosave file");
    assert!(a.session.is_some() && a.ed.path.is_none() && a.untouched_generated());
    // Nobody edited it: nothing to keep.
    assert!(a.change_level(To::Generated(small), "", true));
    assert_eq!(files(), before + 1);
    a.toggle_play();
    assert!(a.ed.is_modified(), "not saved yet");
    a.console_submit("spawn light");
    assert!(!a.untouched_generated());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A world whose start adds one to `kills` in the store Score; `own`: the
/// name and authored values of a store only it has.
fn scored(dir: &std::path::Path, map: &str, own: &str, kills: i32) {
    let wire = r#"{"output": "OnPlayerSpawn", "target": "score", "input": "Increment", "parameter": "kills"}"#;
    let store = |name: &str, store: &str, data: &str| {
        format!(
            r#"{{"type": "logic_state", "pos": [0, 0, 0], "runtime_data": {{"kills": 99}}, "properties": {{"type": "logic_state",
            "name": "{name}", "id": "{map}-{name}", "store_name": "{store}", "initial_data": {data}}}}}"#
        )
    };
    let text = format!(
        r#"{{"brushes": [], "things": [{{"type": "playerstart", "pos": [0, 40, 0], "properties": {{"name": "start", "id": "{map}-s"}},
        "io_connections": [{wire}]}}, {}, {}, {}]}}"#,
        store("score", "Score", &format!(r#"{{"kills": {kills}}}"#)),
        store("own", own, r#"{"here": 1}"#),
        store("alone", "", r#"{"n": 0}"#),
    );
    std::fs::write(dir.join(format!("maps/{map}.json")), text).unwrap();
}

fn two_scored(tag: &str, restore: bool) -> (App, PathBuf) {
    let (_, dir) = app(tag);
    scored(&dir, "first", "One", 10);
    scored(&dir, "next", "Two", 50);
    let ed = Editor::open(
        dir.join("maps/first.json"),
        fio_editor::default_registry(None),
        crate::new_context(),
    )
    .unwrap();
    let mut a = headless_app(ed, dir.clone());
    a.ui.settings.prefs.restore_world = restore;
    (a, dir)
}

/// What the running world's LogicState `name` holds under `key`.
fn held(a: &App, name: &str, key: &str) -> Option<String> {
    let kept = a
        .session
        .as_ref()
        .expect("in Play")
        .kept_stores(&a.ed.world);
    // (Its UUID: a map's made-up ids are replaced as it is read.)
    let props =
        a.ed.world
            .things
            .props
            .iter()
            .find(|p| p.get("name").and_then(|n| n.as_str()) == Some(name))?;
    kept.own
        .get(props.get("id")?.as_str()?)?
        .get(key)
        .map(fio_logic::values::format_value)
}

fn set(a: &mut App, name: &str, key: &str, value: i64) {
    a.session.as_mut().expect("in Play").fire_input(
        &mut a.ed.world,
        name,
        "SetValue",
        &format!("{key}={value}"),
    );
    assert_eq!(held(a, name, key), Some(value.to_string()));
}

fn is(value: &str) -> Option<String> {
    Some(value.into())
}

#[test]
fn stores_go_from_world_to_world_and_back() {
    for restore in [true, false] {
        let (mut a, dir) = two_scored(&format!("stores-{restore}"), restore);
        a.toggle_play();
        // (The start's own output has added one; what the file says a store
        // held when it was saved counts for nothing.)
        assert_eq!(held(&a, "score", "kills"), is("11"));
        set(&mut a, "score", "kills", 20);
        set(&mut a, "own", "here", 2);
        set(&mut a, "alone", "n", 3);
        a.follow_level_change(to("next", ""));
        // The store wins over the next world's own values for it, and the
        // first output there finds it.
        assert_eq!(held(&a, "score", "kills"), is("21"));
        assert_eq!(
            (held(&a, "own", "here"), held(&a, "alone", "n")),
            (is("1"), is("0"))
        );
        set(&mut a, "own", "here", 5);
        a.follow_level_change(to("first", ""));
        // A store the other world has none of has waited here.
        assert_eq!(
            (held(&a, "score", "kills"), held(&a, "own", "here")),
            (is("22"), is("2"))
        );
        assert_eq!(
            held(&a, "alone", "n"),
            is("0"),
            "a store with no name is its LogicState's alone"
        );
        a.follow_level_change(to("next", ""));
        assert_eq!(
            (held(&a, "score", "kills"), held(&a, "own", "here")),
            (is("23"), is("5"))
        );
        set(&mut a, "alone", "n", 8);
        // Stop puts them back with the world, or leaves them as it does it.
        a.toggle_play();
        a.toggle_play();
        let now = [
            held(&a, "score", "kills"),
            held(&a, "own", "here"),
            held(&a, "alone", "n"),
        ];
        assert_eq!(
            now,
            if restore {
                ["51", "1", "0"]
            } else {
                ["24", "5", "8"]
            }
            .map(is)
        );
        a.toggle_play();
        // Switched on since: the next Play is a new game.
        a.ui.settings.prefs.restore_world = true;
        a.toggle_play();
        assert_eq!(held(&a, "score", "kills"), is("51"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_world_opened_in_the_editor_has_its_own_stores() {
    let (mut a, dir) = two_scored("stores-open", false);
    a.toggle_play();
    set(&mut a, "score", "kills", 20);
    a.toggle_play();
    assert!(a.change_level(To::Read(a.find_map("maps/next.json")), "", false));
    a.toggle_play();
    assert_eq!(held(&a, "score", "kills"), is("51"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_save_made_in_the_second_world_has_the_stores_it_has() {
    let (mut a, dir) = two_scored("stores-save", true);
    a.toggle_play();
    set(&mut a, "score", "kills", 20);
    a.follow_level_change(to("next", ""));
    a.console_submit("save trip");
    a.poll_saves(true);
    set(&mut a, "score", "kills", 90);
    a.console_submit("load trip");
    a.poll_saves(true);
    assert_eq!(held(&a, "score", "kills"), is("21"));
    a.follow_level_change(to("first", ""));
    assert_eq!(held(&a, "score", "kills"), is("22"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The weapons, the stores and what is held go along, and nothing else does.
#[test]
fn health_keys_and_cheats_stay_behind() {
    let (mut a, dir) = app("fresh");
    a.toggle_play();
    let p = &mut a.session.as_mut().unwrap().players;
    (
        p.vitals.health,
        p.vitals.armor,
        p.vitals.buddha_mode,
        p.vitals.notarget,
    ) = (40.0, 30.0, true, true);
    p.keys.insert("blue_key".into());
    a.follow_level_change(to("next", ""));
    let p = &a.session.as_ref().unwrap().players;
    let v = &p.vitals;
    assert_eq!(
        (v.health, v.armor, v.buddha_mode, v.notarget, p.keys.len()),
        (100.0, 0.0, false, false, 0)
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `n` ticks of Play, the use key down in the first (`take`).
fn ticks(a: &mut App, n: usize, take: bool) {
    let s = a.session.as_mut().expect("in Play");
    for i in 0..n {
        let input = fio_sim::input::TickInput {
            use_key: take && i == 0,
            ..Default::default()
        };
        s.step(&mut a.ed.world, &input);
    }
}

/// The Props of that UUID: where each is from the player's eye, as far
/// ahead, aside and up; the way it faces from there; its damage; and what it
/// is called.
fn props_of(a: &App, id: &str) -> Vec<([f64; 3], f64, i64, String)> {
    let (t, p) = (
        &a.ed.world.things,
        &a.session.as_ref().unwrap().players.body,
    );
    let own = |r: &usize| t.props[*r].get("id").and_then(Value::as_str) == Some(id);
    let of = |r: usize| {
        let d = [
            t.pos[r].x - f64::from(p.pos[0]),
            t.pos[r].y - f64::from(p.pos[1]),
            t.pos[r].z - f64::from(p.pos[2]),
        ];
        let (s, c) = p.angle.sin_cos();
        let yaw = t.props[r].get("rotation").and_then(Value::as_vec3).unwrap()[1];
        (
            [d[0] * s + d[2] * c, d[0] * c - d[2] * s, d[1]].map(f64::round),
            (yaw - p.angle.to_degrees()).rem_euclid(360.0).round(),
            t.props[r].get("worn").and_then(Value::as_i64).unwrap_or(0),
            t.props[r]
                .get("name")
                .and_then(Value::as_str)
                .unwrap()
                .into(),
        )
    };
    (0..t.len()).filter(own).map(of).collect()
}

/// The owner: "if i am holding a prop and i change map, i should still be
/// holding the same object with the same uuid".
#[test]
fn what_is_held_goes_along() {
    const ID: &str = "0b5a6b0e-5d0e-4c0a-9a53-0c1d2e3f4a5b";
    for physics in [false, true] {
        let (mut a, dir) = app(&format!("held-{physics}"));
        let start = |name: &str, at: [i32; 3], angle: i32| {
            format!(
                r#"{{"type": "playerstart", "pos": {at:?}, "properties": {{"name": "{name}", "id": "{name}", "angle": {angle}}}}}"#
            )
        };
        let floor =
            r#"{"id": "floor", "name": "floor", "pos": [0, -32, 0], "size": [4096, 64, 4096]}"#;
        let write = |map: &str, start: String, more: &str| {
            let text = format!(r#"{{"brushes": [{floor}], "things": [{start}{more}]}}"#);
            std::fs::write(dir.join(format!("maps/{map}.json")), text).unwrap();
        };
        let carried = format!(
            r#", {{"type": "prop_physics", "pos": [0, 60, -90], "properties": {{"type": "prop_physics", "name": "Box", "id": "{ID}",
            "render_mode": "model", "model_path": "none.obj", "collision_size": [16, 16, 16], "rotation": [0, 30, 0],
            "physics_enabled": {physics}, "gravity": true, "carry_enabled": true}}}}"#
        );
        write("first", start("a", [0, 40, 0], 180), &carried);
        write("next", start("b", [500, 40, 300], 90), "");
        a.change_level(To::Read(a.find_map("maps/first.json")), "", false);
        a.toggle_play();
        ticks(&mut a, 2, false);
        let turn = (0..8).find(|_| {
            ticks(&mut a, 1, true);
            let held = a
                .session
                .as_ref()
                .unwrap()
                .players
                .hands
                .held_thing()
                .is_some();
            if !held {
                a.session.as_mut().unwrap().players.body.angle += std::f64::consts::FRAC_PI_4;
                ticks(&mut a, 1, false);
            }
            held
        });
        assert!(turn.is_some(), "it is in the hands");
        ticks(&mut a, 90, false);
        let h = a
            .session
            .as_ref()
            .unwrap()
            .players
            .hands
            .held_thing()
            .unwrap();
        a.ed.world.set_thing_property(h, "worn", Value::Int(7));
        let had = props_of(&a, ID);
        assert_eq!((had.len(), had[0].2, &*had[0].3), (1, 7, "Box"), "{had:?}");

        let same = |a: &mut App, wait: usize| {
            ticks(a, wait, false);
            let now = props_of(a, ID);
            assert_eq!(now.len(), 1, "{now:?}");
            let far = (0..3)
                .map(|k| (now[0].0[k] - had[0].0[k]).abs())
                .fold(0.0, f64::max);
            let turned = (now[0].1 - had[0].1 + 180.0).rem_euclid(360.0) - 180.0;
            // (Players come down onto the floor in the first ticks.)
            let near = if wait < 10 { 12.0 } else { 3.0 };
            assert!(
                far <= near && turned.abs() <= 3.0,
                "{physics}, {wait}: {had:?}, {now:?}"
            );
            assert_eq!((now[0].2, &*now[0].3), (7, "Box"));
            let s = a.session.as_ref().unwrap();
            let row =
                a.ed.world
                    .things
                    .row(s.players.hands.held_thing().expect("held"))
                    .unwrap();
            assert_eq!(
                a.ed.world.things.props[row]
                    .get("id")
                    .and_then(Value::as_str),
                Some(ID)
            );
        };
        a.follow_level_change(to("next", ""));
        same(&mut a, 1);
        same(&mut a, 90);
        // Back where it is from there is no second one.
        a.follow_level_change(to("first", ""));
        same(&mut a, 90);
        a.follow_level_change(to("next", ""));
        same(&mut a, 2);
        // It is put down like any other, and a save has it.
        ticks(&mut a, 1, true);
        ticks(&mut a, 120, false);
        assert!(a.session.as_ref().unwrap().players.hands.held.is_none());
        let lies = props_of(&a, ID);
        assert!(lies.len() == 1 && lies[0].0[2] < had[0].0[2], "{lies:?}");
        a.console_submit("save box");
        a.poll_saves(true);
        a.console_submit("load box");
        a.poll_saves(true);
        assert_eq!(props_of(&a, ID), lies);
        // The map has none of it.
        a.toggle_play();
        assert!(!a.ed.is_modified());
        let ids = |a: &App| {
            a.ed.world
                .things
                .props
                .iter()
                .filter(|p| p.get("id").and_then(Value::as_str) == Some(ID))
                .count()
        };
        assert_eq!(ids(&a), 0);
        // Nor has the one it is from changed.
        assert!(a.change_level(To::Read(a.find_map("maps/first.json")), "", false));
        assert_eq!(ids(&a), 1);
        let r =
            a.ed.world
                .things
                .props
                .iter()
                .position(|p| p.get("id").and_then(Value::as_str) == Some(ID))
                .unwrap();
        assert_eq!(a.ed.world.things.pos[r].to_array(), [0.0, 60.0, -90.0]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

/// The generator's Multiplayer tab: what is rolled leaves the map alone
/// until it is accepted; then it is the map, with a floor under the start.
#[test]
fn an_arena_is_rolled_looked_at_and_accepted() {
    let (mut a, dir) = app("arena");
    let ctx = egui::Context::default();
    a.toggle_procedural();
    assert!(a.generator_on() && a.ui.procedural.tab == 1);
    a.accept_arena();
    a.roll_arena(3);
    for _ in 0..6000 {
        a.arena_came(&ctx);
        if a.ui.procedural.rolled.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(a.ed.world.brushes.len(), 1, "nothing is built yet");
    a.accept_arena();
    assert!(a.ed.world.brushes.len() > 20 && a.untouched_generated());
    a.toggle_play();
    assert!(!a.generator_on());
    let floor = at(&a)[1];
    for _ in 0..120 {
        a.session
            .as_mut()
            .unwrap()
            .step(&mut a.ed.world, &Default::default());
    }
    assert!((at(&a)[1] - floor).abs() < 80.0, "{floor} {:?}", at(&a));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Sections in the open map: moved, turned, taken away and added, with
/// what stands in them; each is one step that undo takes back, and only
/// the brushes about it are others.
#[test]
fn sections_of_an_arena_are_changed_in_the_open_map() {
    use fio_app::arena_gen::{roll, Params};
    let (mut a, dir) = app("arena_sections");
    a.toggle_procedural();
    let p = Params::default();
    let arena = roll(&p, 3);
    let map = arena.build(&p);
    a.ui.sections3.coming = Some((arena.clone(), p));
    a.load_generated(map);
    let look = |a: &App| {
        let w = &a.ed.world;
        let b: Vec<String> = w.brushes.records.iter().map(fio_json_text).collect();
        let t: Vec<String> = (0..w.things.len())
            .map(|r| format!("{} {:?}", w.things.ids[r], w.things.pos[r]))
            .collect();
        let sorted = |mut v: Vec<String>| {
            v.sort();
            v
        };
        (sorted(b), sorted(t))
    };
    let was = look(&a);
    let i = *arena.sections().last().unwrap();
    let steps: [(&str, Box<dyn Fn(&mut App)>); 4] = [
        ("move", Box::new(move |a| a.section_move(i, (0, 6, 0)))),
        ("turn", Box::new(move |a| a.section_turn(i))),
        ("remove", Box::new(move |a| a.section_remove(i))),
        ("add", Box::new(|a| a.prefab_add(5, 0))),
    ];
    let mut before = vec![was.clone()];
    for (what, go) in &steps {
        let serial = a.ed.undo_serial();
        go(&mut a);
        let now = look(&a);
        assert_ne!(a.ed.undo_serial(), serial, "{what}: {}", a.ui.status);
        assert_ne!(&now, before.last().unwrap(), "{what}");
        let made =
            a.ui.sections3
                .arena
                .as_ref()
                .unwrap()
                .brushes(p_look())
                .len();
        assert_eq!(
            now.0.len(),
            made,
            "{what}: no brush twice, none left behind"
        );
        before.push(now);
    }
    for n in (0..steps.len()).rev() {
        a.ed.undo();
        a.sections_follow();
        assert_eq!(look(&a), before[n], "undo of {}", steps[n].0);
        let made =
            a.ui.sections3
                .arena
                .as_ref()
                .unwrap()
                .brushes(p_look())
                .len();
        assert_eq!(
            before[n].0.len(),
            made,
            "the sections came back with {}",
            steps[n].0
        );
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

fn p_look() -> usize {
    fio_app::arena_gen::Params::default().look
}

fn fio_json_text(m: &fio_json::Map) -> String {
    let at = |k: &str| m.get(k).map(fio_json::dumps_compact).unwrap_or_default();
    format!("{} {} {}", at("name"), at("pos"), at("size"))
}

/// The same with the pointer, in the whole editor: a section is dragged in
/// the 3D view and let go; without the generator nothing is dragged.
#[test]
fn a_section_is_dragged_with_the_pointer() {
    use egui::{pos2, vec2, Event, Modifiers, PointerButton, Rect};
    use fio_app::arena_gen::{Arena, Params};
    let (mut a, dir) = app("arena_drag");
    a.load_generated(Arena::default().build(&Params::default()));
    a.toggle_procedural();
    // Two middles: they stand side by side.
    a.prefab_add(4, 0);
    a.prefab_add(4, 0);
    let ctx = egui::Context::default();
    crate::qt::install_fonts(&ctx, &fio_sim::assets::default_project_root(), 9.0);
    a.egui_ctx = ctx.clone();
    let mut time = 0.0;
    let mut frame = |a: &mut App, events: Vec<Event>| {
        time += 0.02;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1200.0));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(time),
            events,
            ..Default::default()
        };
        a.sync_scene();
        let mut out = ctx.run_ui(input, |ui| a.draw_ui(ui));
        out.textures_delta.clear();
        a.sim_home();
    };
    let held = |pos, pressed| Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    for _ in 0..5 {
        frame(&mut a, vec![]);
    }
    let arena = a.ui.sections3.arena.clone().unwrap();
    let last = *arena.sections().last().unwrap();
    let (at, blocks) = a.section_on_screen(last).expect("it is in a view");
    let steps = |to: egui::Pos2| (1..=8).map(move |n| at + (to - at) * (n as f32 / 8.0));
    // Out into the open by three blocks, then let go.
    let to = at + vec2(blocks * 3.0, 0.0);
    frame(&mut a, vec![Event::PointerMoved(at)]);
    frame(&mut a, vec![held(at, true)]);
    for p in steps(to) {
        frame(&mut a, vec![Event::PointerMoved(p)]);
    }
    assert!(a.sections_state().0, "it is held");
    let (was, serial) = (arena.bounds(last).unwrap(), a.ed.undo_serial());
    frame(&mut a, vec![held(to, false)]);
    frame(&mut a, vec![]);
    assert_ne!(a.ed.undo_serial(), serial, "{}", a.ui.status);
    let now = a.ui.sections3.arena.as_ref().unwrap().bounds(last).unwrap();
    assert!((now.0[0] - was.0[0]).abs() + (now.0[2] - was.0[2]).abs() >= 512.0);
    // Closed: the same gesture is the editor's own.
    a.toggle_procedural();
    frame(&mut a, vec![held(to, true)]);
    frame(&mut a, vec![Event::PointerMoved(at)]);
    assert!(!a.sections_state().0);
    std::fs::remove_dir_all(&dir).unwrap();
}

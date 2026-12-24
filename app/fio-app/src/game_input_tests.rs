//! The keys a map gives its game, from the press to the wires, in a
//! window-less app: what is given, what stays Fio's, and what is never told.

use crate::console_tests::{props, run, thing};
use crate::game_input::Press;
use crate::{headless_app, App};
use fio_app::pause_menu::PauseMenu;
use fio_editor::{Command, Editor};
use fio_json::Value;
use fio_sim::interact::LevelCompleteUi;
use fio_sim::io_host::LevelChange;
use winit::event::MouseButton;
use winit::keyboard::{KeyCode, ModifiersState};

/// Every press and release the game is told of runs a command.
fn app(tag: &str, keys: &str) -> App {
    let doc = format!(
        r#"{{"version": 5, "brushes": [{{"id": "b", "name": "floor", "pos": [0, -32, 0], "size": [2048, 64, 2048]}}], "things": [
        {{"type": "playerstart", "pos": [0, 40, 0], "properties": {{"type": "playerstart", "name": "start", "id": "t-start", "primary": true, "game_keys": "{keys}"}}}},
        {{"type": "logic_command", "pos": [0, 300, 0], "properties": {{"type": "logic_command", "name": "cmd", "id": "t-cmd"}}}}]}}"#
    );
    let dir = std::env::temp_dir().join(format!("fio-keys-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("maps")).unwrap();
    let path = dir.join("maps/keys.json");
    std::fs::write(&path, doc).unwrap();
    let project = fio_sim::assets::default_project_root();
    let cx = fio_entities::EntityContext::deterministic();
    let mut a = headless_app(Editor::open(&path, fio_editor::default_registry(Some(&project)), cx).unwrap(), dir);
    run(&mut a, "connect start OnKeyDown cmd RunCommand 0 +{value}");
    run(&mut a, "connect start OnKeyUp cmd RunCommand 0 -{value}");
    a
}

/// Playing, with the mouse taken.
fn play(tag: &str, keys: &str) -> App {
    let mut a = app(tag, keys);
    a.toggle_play();
    a.grabbed = true;
    told(&mut a);
    a
}

/// What a frame of one tick tells the game.
fn told(a: &mut App) -> Vec<String> {
    let mut s = a.session.take().unwrap();
    let run = !a.world_paused();
    a.feed_game_keys(&mut s, run);
    if run {
        s.tick_on(&mut a.ed.world);
    }
    let out = std::mem::take(&mut s.gameplay.state.console_commands);
    a.session = Some(s);
    out.into_iter().map(|c| c.to_string()).collect()
}

fn press(a: &mut App, k: KeyCode) -> bool {
    a.game_press(Press::Key(k), false)
}
fn release(a: &mut App, k: KeyCode) {
    a.game_release(Press::Key(k));
}

#[test]
fn a_listed_key_is_the_games_and_the_rest_are_not_told() {
    let mut a = play("listed", "Tab, W, 1, mouse 4, comma");
    assert!(press(&mut a, KeyCode::Tab), "the game's alone");
    assert!(a.game_press(Press::Key(KeyCode::Tab), true), "a repeat is nobody's");
    assert!(press(&mut a, KeyCode::Digit1), "no weapon slot");
    assert!(!press(&mut a, KeyCode::KeyW), "still walks");
    a.game_press(Press::Mouse(MouseButton::Back), false);
    press(&mut a, KeyCode::Comma);
    assert!(!press(&mut a, KeyCode::KeyR) && !press(&mut a, KeyCode::Escape) && !press(&mut a, KeyCode::F2));
    release(&mut a, KeyCode::Tab);
    release(&mut a, KeyCode::KeyR);
    assert_eq!(told(&mut a), ["+Tab", "+1", "+W", "+Mouse4", "+Comma", "-Tab"]);
    assert!(told(&mut a).is_empty());
}

#[test]
fn both_keys_of_a_name_are_one() {
    let mut a = play("both", "Shift, 3");
    press(&mut a, KeyCode::ShiftLeft);
    press(&mut a, KeyCode::ShiftRight);
    release(&mut a, KeyCode::ShiftLeft);
    press(&mut a, KeyCode::Numpad3);
    assert_eq!(told(&mut a), ["+Shift", "+3"]);
    release(&mut a, KeyCode::ShiftRight);
    release(&mut a, KeyCode::Numpad3);
    assert_eq!(told(&mut a), ["-Shift", "-3"]);
}

/// Held as the keyboard goes elsewhere, a key is let go of; pressed there,
/// it is not told.
#[test]
fn what_is_typed_elsewhere_is_never_told() {
    type Change = fn(&mut App, bool);
    let away: [(&str, Change); 5] = [
        ("pause menu", |a, on| a.pause = on.then(|| PauseMenu::new(a.slots_page(true)))),
        ("console", |a, on| a.ui.console_overlay = on),
        ("mouse free (a dialog, another window)", |a, on| a.grabbed = !on),
        ("Zoom screen", |a, on| a.gui_play.holds = on),
        ("end of the level", |a, on| {
            let change = LevelChange { target_map: None, destination_spawn: String::new(), generate: false, generator_params: None };
            a.play_hud.state.level_complete = on.then_some(LevelCompleteUi { change, title: "", button_text: "" });
        }),
    ];
    let mut a = play("away", "R");
    for (what, change) in away {
        press(&mut a, KeyCode::KeyR);
        assert_eq!(told(&mut a), ["+R"], "{what}");
        change(&mut a, true);
        assert!(!press(&mut a, KeyCode::KeyR), "{what}");
        let mut then = told(&mut a);
        release(&mut a, KeyCode::KeyR);
        press(&mut a, KeyCode::KeyR);
        release(&mut a, KeyCode::KeyR);
        change(&mut a, false);
        then.extend(told(&mut a));
        assert_eq!(then, ["-R"], "{what}");
    }
    // Nor in the editor.
    a.toggle_play();
    a.grabbed = true;
    assert!(!press(&mut a, KeyCode::KeyR));
}

#[test]
fn combinations_and_settings_keys_stay_the_users() {
    let mut a = play("combos", "R, K, L");
    for m in [ModifiersState::CONTROL, ModifiersState::ALT, ModifiersState::SUPER] {
        a.mods = m;
        assert!(!press(&mut a, KeyCode::KeyR));
    }
    a.mods = ModifiersState::SHIFT;
    assert!(press(&mut a, KeyCode::KeyR), "running");
    a.mods = ModifiersState::empty();
    a.ui.settings.prefs.keys.console = "K".into();
    assert!(!press(&mut a, KeyCode::KeyK));
    assert!(press(&mut a, KeyCode::KeyL));
    assert_eq!(told(&mut a), ["+R", "+L"]);
}

/// Saved with a key down, it is up when the save comes back.
#[test]
fn a_save_with_a_key_down_comes_back_with_it_up() {
    let mut a = play("save", "R");
    press(&mut a, KeyCode::KeyR);
    assert_eq!(told(&mut a), ["+R"]);
    run(&mut a, "save keys");
    a.poll_saves(true);
    release(&mut a, KeyCode::KeyR);
    assert_eq!(told(&mut a), ["-R"]);
    run(&mut a, "load keys");
    a.poll_saves(true);
    assert_eq!(told(&mut a), ["-R"]);
    assert!(told(&mut a).is_empty());
}

#[test]
fn a_wrong_name_is_told_in_play_and_by_validate() {
    let mut a = app("wrong", "R, Escape, Wibble");
    let v = fio_app::map_reports::validate(&a.ed.world);
    let said: Vec<&str> = v.problems.iter().map(|p| p.message.as_str()).collect();
    assert_eq!(said, ["'Escape' stays Fio's own: a game cannot have it.", "'Wibble' is not a key Fio knows."]);
    a.toggle_play();
    let before = a.ui.console.entries().len();
    told(&mut a);
    told(&mut a);
    let lines: Vec<String> = a.ui.console.entries().iter().skip(before).map(|e| e.plain()).collect();
    assert_eq!(lines.iter().filter(|l| l.contains("Game keys: ")).count(), 2, "{lines:?}");
}

/// Kept in the map as written, and each key an output to wire.
#[test]
fn the_keys_are_kept_and_offered_as_outputs() {
    let mut a = app("kept", "tab, R");
    let path = a.root.join("maps/again.json");
    a.edit_now(Command::SaveAs(path.clone()));
    let b = Editor::open(&path, fio_editor::default_registry(None), fio_entities::EntityContext::deterministic()).unwrap();
    let mut b = headless_app(b, a.root.clone());
    assert_eq!(props(&b, "start").get("game_keys"), Some(&Value::Str("tab, R".into())));
    let start = thing(&b, "start");
    let outputs = fio_app::logic_graph::output_names(&b.ed.world, start);
    assert!(["OnKeyDown", "OnKeyUp", "OnKey_Tab", "OnKey_R"].iter().all(|o| outputs.contains(&o.to_string())), "{outputs:?}");
    run(&mut b, "connect start OnKey_Tab cmd RunCommand 0 menu");
    assert!(fio_app::map_reports::validate(&b.ed.world).problems.is_empty());
    b.toggle_play();
    b.grabbed = true;
    told(&mut b);
    press(&mut b, KeyCode::Tab);
    assert_eq!(told(&mut b), ["+Tab", "menu"]);
}

/// In split screen the second player's keys are told as theirs, and still do
/// what they do. (Their jump is a Ctrl, which stops nobody's keys.)
#[test]
fn the_second_players_keys_are_told_as_theirs() {
    let mut a = play("second", "Up, Enter, R");
    run(&mut a, "connect start OnKeyDown cmd RunCommand 0 by !activator");
    let mut s = a.session.take().unwrap();
    s.add_player(&a.ed.world).unwrap();
    a.session = Some(s);
    a.read_second(None, 0.0);
    a.keys.insert(KeyCode::ControlRight);
    a.mods = ModifiersState::CONTROL;
    assert!(!press(&mut a, KeyCode::ArrowUp) && !press(&mut a, KeyCode::Enter), "still walk and use");
    assert!(press(&mut a, KeyCode::KeyR), "the first player's, and the game's alone");
    assert_eq!(told(&mut a), ["+R", "by !player", "+Up", "by !player2", "+Enter", "by !player2"]);
}

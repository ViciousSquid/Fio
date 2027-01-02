//! GUIs on the players' screens (`fio_sim::gui_on_screen`, Rust only) in
//! Play: shown and hidden, the pointer, two players, saves.

use fio_json::Value;
use fio_sim::gui;
use fio_sim::gui_on_screen::{self as flat, place};
use fio_sim::gui_runtime::ViewShape;
use fio_sim::input::{Action, Actions, PlayerInput};
use fio_sim::session::PlaySession;
use fio_world::World;

/// A brush that carries the GUI `layout`, hidden in the world.
fn carrier(name: &str, layout: &str, wires: &str) -> String {
    format!(
        r#"{{"id":"{name}","name":"{name}","hidden":true,"pos":[0,900,0],"size":[16,16,16],
            "textures":{{"north":"tools/gui.png"}},"io_connections":[{wires}],"gui_faces":{{"north":{layout}}}}}"#
    )
}

fn wire(output: &str, target: &str, input: &str, parameter: &str) -> String {
    format!(r#"{{"output":"{output}","target":"{target}","input":"{input}","parameter":"{parameter}","delay":0.0,"fire_once":false}}"#)
}

/// A log on everyone's screen, and a menu with a Go and a Close button that
/// `more` makes what the test wants; the trigger at x 1000 shows the menu.
fn play(n: usize, more: &str) -> (World, PlaySession) {
    let log = carrier(
        "Log",
        r#"{"size":[400,100],"on_screen":true,"screen_anchor":"top","elements":[
            {"type":"text","name":"said","rect":[0,0,400,50],"text":""},
            {"type":"text","name":"health","rect":[0,50,400,50],"text":"{player.health}"}]}"#,
        "",
    );
    let wires = [
        wire("OnGuiShown", "Log", "SetGuiText", "said,shown"),
        wire("OnGuiHidden", "Log", "SetGuiText", "said,hidden"),
        wire("OnGo", "Log", "SetGuiText", "said,went"),
        wire("OnClose", "Menu", "GuiOff", ""),
    ];
    let menu = carrier(
        "Menu",
        &format!(
            r#"{{"size":[200,200],"enabled":false,"on_screen":true,"screen_size":0.5,"elements":[
            {{"type":"button","name":"Go","rect":[50,50,100,100],"text":"Go"}},
            {{"type":"button","name":"Close","rect":[150,0,50,50],"text":"X"}}]{more}}}"#
        ),
        &wires.join(","),
    );
    let trigger = format!(
        r#"{{"id":"T","name":"T","pos":[1000,64,0],"size":[128,128,128],"is_trigger":true,"trigger_activation":"touch",
            "trigger_type":"Multiple","trigger_poll_interval":0.25,"io_connections":[{}]}}"#,
        wire("OnStartTouch", "Menu", "GuiOn", "")
    );
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}},{log},{menu},{trigger}],
            "things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"type":"playerstart","name":"Start","id":"start","primary":true,
                "starting_weapon":"gun1"}}}}]}}"#
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    for _ in 1..n {
        s.add_player(&w).unwrap();
    }
    for place in 0..n {
        s.set_gui_view(place, ViewShape { aspect: 2.0, height_px: 100.0, ..Default::default() });
    }
    s.tick_on(&mut w);
    (w, s)
}

const POINTER: &str = r#","takes_pointer":true"#;
const ACTIVATOR: &str = r#","seen_by":"!activator","takes_pointer":true"#;

fn names(s: &mut PlaySession, w: &World, place: usize) -> Vec<String> {
    let name = |g: &flat::ScreenGui| match g.carrier {
        fio_world::ObjectRef::Brush(h) => w.brushes.record(h).unwrap().get("name").unwrap().as_str().unwrap().to_string(),
        _ => unreachable!(),
    };
    s.screen_guis(w, place).iter().map(name).collect()
}

/// What the log says to the player at `place`.
fn log(s: &mut PlaySession, w: &World, place: usize) -> [String; 2] {
    let g = &s.screen_guis(w, place)[0];
    [g.views[0].text.clone(), g.views[1].text.clone()]
}

fn act(s: &mut PlaySession, w: &mut World, place: usize, look: (f64, f64), actions: &[Action]) {
    let mut p = PlayerInput { look, ..Default::default() };
    p.actions = actions.iter().fold(Actions::NONE, |all, &a| all.with(a));
    s.set_input(place, p);
    s.tick_on(w);
    s.set_input(place, PlayerInput::default());
}

fn walk_in(s: &mut PlaySession, w: &mut World, place: usize) {
    s.players[place].body.pos.x = 1000.0;
    s.players[place].body.pos.z = 0.0;
    // (A trigger looks four times a second.)
    for _ in 0..20 {
        s.tick_on(w);
    }
}

fn layout(json: &str) -> fio_json::Map {
    fio_json::parse(json).unwrap().as_object().unwrap().clone()
}

#[test]
fn it_is_placed_by_the_views_height() {
    let at = |anchor: &str, size: f64, aspect: f64| {
        place(&layout(&format!(r#"{{"size":[200,100],"on_screen":true,"screen_anchor":"{anchor}","screen_size":{size}}}"#)), aspect)
    };
    let near = |a: [f64; 4], b: [f64; 4]| assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9), "{a:?} {b:?}");
    near(at("centre", 0.5, 2.0), [0.5, 0.25, 1.0, 0.5]);
    near(at("top_left", 0.25, 2.0), [0.02, 0.02, 0.5, 0.25]);
    near(at("bottom_right", 0.25, 2.0), [1.48, 0.73, 0.5, 0.25]);
    near(at("top", 0.25, 2.0), [0.75, 0.02, 0.5, 0.25]);
    near(at("fill", 0.25, 4.0), [1.0, 0.0, 2.0, 1.0]);
    // Wider than half a split screen: smaller, its shape kept.
    near(at("centre", 0.8, 1.0), [0.0, 0.25, 1.0, 0.5]);
    near(at("nonsense", 0.5, 2.0), [0.5, 0.25, 1.0, 0.5]);
}

#[test]
fn it_is_shown_and_hidden_by_the_guis_inputs() {
    let (mut w, mut s) = play(1, "");
    assert_eq!(names(&mut s, &w, 0), ["Log"]);
    for (input, shown, said) in [
        ("GuiOn", true, "shown"),
        ("GuiOff", false, "hidden"),
        ("ToggleGui", true, "shown"),
        ("ToggleGui", false, "hidden"),
    ] {
        s.fire_input(&mut w, "Menu", input, "");
        assert_eq!(names(&mut s, &w, 0).len(), if shown { 2 } else { 1 });
        assert_eq!(log(&mut s, &w, 0)[0], said);
    }
    // Told what it is already, it says nothing.
    s.fire_input(&mut w, "Log", "SetGuiText", "said,-");
    s.fire_input(&mut w, "Menu", "GuiOff", "");
    assert_eq!(log(&mut s, &w, 0)[0], "-");
    // Without the pointer, nothing of the player is held.
    s.fire_input(&mut w, "Menu", "GuiOn", "");
    let angle = s.players.body.angle;
    act(&mut s, &mut w, 0, (50.0, 0.0), &[]);
    assert!(s.players.body.angle != angle && !s.gui_holds_player());
    // Nothing is worked out again while nothing changes.
    let held = |s: &mut PlaySession, w: &World| {
        let g = &s.screen_guis(w, 0)[1];
        (g.layout.clone(), g.views.clone())
    };
    let before = held(&mut s, &w);
    s.tick_on(&mut w);
    let after = held(&mut s, &w);
    assert!(std::sync::Arc::ptr_eq(&before.0, &after.0) && std::sync::Arc::ptr_eq(&before.1, &after.1));
}

#[test]
fn the_pointer_presses_its_buttons_and_the_player_stands_still() {
    let (mut w, mut s) = play(1, POINTER);
    s.fire_input(&mut w, "Menu", "GuiOn", "");
    s.tick_on(&mut w);
    let (angle, ammo) = (s.players.body.angle, s.players.arms.ammo);
    // In the middle: on Go. The fire button presses it, and shoots nothing.
    assert_eq!(s.players.gui.pointer, Some((0.0, 0.5)));
    assert_eq!(s.gui_focus().unwrap().hit, Some((0, -1)));
    assert!(s.click());
    s.tick_on(&mut w);
    assert_eq!(log(&mut s, &w, 0)[0], "went");
    assert!(s.screen_guis(&w, 0)[1].focus.as_ref().unwrap().pressed);
    assert_eq!((s.players.body.angle, s.players.arms.ammo), (angle, ammo));
    // A view that changes its shape leaves the pointer on the button.
    s.set_gui_view(0, ViewShape { aspect: 1.0, height_px: 100.0, ..Default::default() });
    s.tick_on(&mut w);
    assert_eq!(s.gui_focus().unwrap().hit, Some((0, -1)));
    s.set_gui_view(0, ViewShape { aspect: 2.0, height_px: 100.0, ..Default::default() });
    // The use key does as well.
    s.fire_input(&mut w, "Log", "SetGuiText", "said,-");
    act(&mut s, &mut w, 0, (0.0, 0.0), &[Action::Use]);
    assert_eq!(log(&mut s, &w, 0)[0], "went");
    // Off the GUI, a click is nobody's. The view is 100 counts high.
    act(&mut s, &mut w, 0, (-80.0, 0.0), &[]);
    assert_eq!((s.gui_focus(), s.players.gui.pointer), (None, Some((-0.8, 0.5))));
    s.fire_input(&mut w, "Log", "SetGuiText", "said,-");
    s.click();
    s.tick_on(&mut w);
    assert_eq!((log(&mut s, &w, 0)[0].as_str(), s.players.arms.ammo), ("-", ammo));
    // Its Close button's wire hides it, and the player looks about again.
    act(&mut s, &mut w, 0, (98.0, -18.0), &[]);
    assert_eq!(s.gui_focus().unwrap().hit, Some((1, -1)));
    s.click();
    s.tick_on(&mut w);
    s.tick_on(&mut w);
    assert!(!s.gui_holds_player() && s.players.gui.focus.is_none());
    assert_eq!(log(&mut s, &w, 0)[0], "hidden");
    act(&mut s, &mut w, 0, (50.0, 0.0), &[]);
    assert_ne!(s.players.body.angle, angle);
}

#[test]
fn escape_hides_the_uppermost() {
    let (mut w, mut s) = play(1, POINTER);
    assert!(!s.close_screen_gui(0));
    s.fire_input(&mut w, "Menu", "GuiOn", "");
    s.tick_on(&mut w);
    assert!(s.close_screen_gui(0));
    s.tick_on(&mut w);
    s.tick_on(&mut w);
    assert_eq!(log(&mut s, &w, 0)[0], "hidden");
    assert_eq!(names(&mut s, &w, 0), ["Log"]);
    assert!(!s.gui_holds_player() && !s.close_screen_gui(0));
}

#[test]
fn the_dead_have_no_pointer() {
    let (mut w, mut s) = play(1, POINTER);
    s.fire_input(&mut w, "Menu", "GuiOn", "");
    s.tick_on(&mut w);
    s.players.vitals.health = 0.0;
    for _ in 0..3 {
        s.tick_on(&mut w);
    }
    assert!(s.players.vitals.dead && !s.gui_holds_player());
    // It is still there to be read.
    assert_eq!(names(&mut s, &w, 0).len(), 2);
}

#[test]
fn each_player_has_their_own() {
    let (mut w, mut s) = play(2, ACTIVATOR);
    s.players[1].vitals.health = 40.0;
    // The same GUI shows each their own values.
    assert_eq!(log(&mut s, &w, 0)[1], "100");
    assert_eq!(log(&mut s, &w, 1)[1], "40");
    // The second sets off the trigger: only they see the menu.
    walk_in(&mut s, &mut w, 1);
    assert_eq!((names(&mut s, &w, 0).len(), names(&mut s, &w, 1).len()), (1, 2));
    assert!(!s.players[0].gui.holds_player() && s.players[1].gui.holds_player());
    act(&mut s, &mut w, 1, (0.0, 0.0), &[Action::Use]);
    assert_eq!(log(&mut s, &w, 0)[0], "went");
    // The first as well; one closing theirs leaves the other's.
    walk_in(&mut s, &mut w, 0);
    assert!(s.players[0].gui.holds_player() && s.players[1].gui.holds_player());
    s.close_screen_gui(1);
    s.tick_on(&mut w);
    s.tick_on(&mut w);
    assert!(s.players[0].gui.holds_player() && !s.players[1].gui.holds_player());
    assert_eq!((names(&mut s, &w, 0).len(), names(&mut s, &w, 1).len()), (2, 1));
}

#[test]
fn a_save_keeps_which_are_shown_and_to_whom() {
    let (mut w, mut s) = play(2, ACTIVATOR);
    walk_in(&mut s, &mut w, 1);
    s.fire_input(&mut w, "Log", "GuiOff", "");
    let saved = s.capture_save(&w, "m", "now");
    s.fire_input(&mut w, "Log", "GuiOn", "");
    s.close_screen_gui(1);
    s.tick_on(&mut w);
    assert_eq!((names(&mut s, &w, 0), names(&mut s, &w, 1)), (vec!["Log".to_string()], vec!["Log".to_string()]));
    let plan = fio_format::savegame::plan(saved, None, "m", false).unwrap();
    s.restore_save(&mut w, plan);
    s.tick_on(&mut w);
    assert_eq!((names(&mut s, &w, 0), names(&mut s, &w, 1)), (vec![], vec!["Menu".to_string()]));
    assert!(s.players[1].gui.holds_player());
    // Stop leaves the map as it was made.
    s.stop(&mut w);
    let menu = (0..w.brushes.len()).map(|r| &w.brushes.records[r]).find(|r| r.get("name").and_then(Value::as_str) == Some("Menu"));
    let l = gui::layout_for(menu.unwrap(), "north").unwrap();
    assert!(!l.contains_key(flat::SHOWN_TO) && !l.get("enabled").unwrap().truthy());
}

/// In the world its face takes no aim, and the higher order is on top.
#[test]
fn order_and_outputs() {
    let (mut w, mut s) = play(1, r#","screen_order":-1"#);
    s.fire_input(&mut w, "Menu", "GuiOn", "");
    assert_eq!(names(&mut s, &w, 0), ["Menu", "Log"]);
    let on = layout(r#"{"on_screen":true,"needs_key":true}"#);
    let outputs = gui::outputs_of(&[&on]);
    assert!(outputs.iter().any(|o| o == "OnGuiShown") && !outputs.iter().any(|o| o == "OnUnlocked"));
    assert!(!gui::outputs_of(&[&layout("{}")]).iter().any(|o| o == "OnGuiShown"));
}

fn start_props(w: &mut World, key: &str, value: Value) {
    let row = (0..w.things.len()).find(|&r| &*w.things.kind[r] == "playerstart").unwrap();
    w.things.props[row].insert(key, value);
}

fn die(s: &mut PlaySession, w: &mut World) {
    s.players.vitals.health = 0.0;
    s.players.vitals.dead = true;
    s.tick_on(w);
}

fn hud(s: &PlaySession, w: &World) -> fio_sim::hud::Hud {
    let mut h = fio_sim::hud::Hud::default();
    h.read(w, s);
    h
}

/// The death screen is Fio's, the map's own words, or none; and only a map
/// with none gives a dead player the pointer, for its own "Try again".
#[test]
fn a_map_has_its_own_death_screen_or_none() {
    use fio_sim::hud::{DeathScreen, DEATH_LINE, DEATH_SCREEN, DEATH_TITLE};
    let shown = |s: &mut PlaySession, w: &mut World| {
        walk_in(s, w, 0);
        assert!(s.players[0].gui.pointer.is_some());
    };
    let (mut w, mut s) = play(1, POINTER);
    assert_eq!(hud(&s, &w).death, None, "alive");
    shown(&mut s, &mut w);
    die(&mut s, &mut w);
    assert_eq!(hud(&s, &w).death, Some(DeathScreen::default()));
    assert!(s.players[0].gui.pointer.is_none() && !s.click(), "as it always was");
    start_props(&mut w, DEATH_TITLE, Value::Str(" GAME\nOVER ".into()));
    start_props(&mut w, DEATH_LINE, Value::Str("x".repeat(100_000).into()));
    let own = hud(&s, &w).death.unwrap();
    assert_eq!((own.title.as_str(), own.line.len()), ("GAME OVER", 200));

    let (mut w, mut s) = play(1, POINTER);
    start_props(&mut w, DEATH_SCREEN, Value::Bool(false));
    shown(&mut s, &mut w);
    let ammo = s.players.arms.ammo;
    die(&mut s, &mut w);
    s.tick_on(&mut w);
    assert!(hud(&s, &w).dead && hud(&s, &w).death.is_none());
    // The pointer is in the middle, on Go; it moves, and a click presses.
    assert!(s.players[0].gui.pointer.is_some());
    let at = s.players[0].gui.pointer.unwrap();
    let before = s.players.body.pos;
    act(&mut s, &mut w, 0, (3.0, 0.0), &[Action::Jump]);
    assert!(s.players[0].gui.pointer.unwrap().0 > at.0);
    act(&mut s, &mut w, 0, (0.0, 0.0), &[Action::Use]);
    assert_eq!(log(&mut s, &w, 0)[0], "went");
    assert!(s.click(), "the fire button is the GUI's too");
    s.tick_on(&mut w);
    assert_eq!((s.players.arms.ammo, s.players.body.pos), (ammo, before), "nothing shot, nobody walked");
    // Back again, and dying again.
    assert!(s.respawn_player(&w, 0, None));
    s.tick_on(&mut w);
    assert!(!hud(&s, &w).dead);
}

/// A bar's level goes by its value and what it is full at.
#[test]
fn a_bar_shows_a_number_as_a_length() {
    use gui::bar_level;
    for (value, full, level) in [
        ("50", "100", 500), ("50", "", 500), ("50", "0", 500), ("150", "100", 1000), ("-5", "100", 0), ("0", "100", 0),
        ("", "100", 0), ("nan", "100", 0), ("inf", "100", 0), ("0.001", "100", 1), (" 1 ", "4", 250), ("full", "100", 0),
        ("1e300", "1e-300", 1000),
    ] {
        assert_eq!(bar_level(value, full), level, "{value} of {full}");
    }
    let bar = carrier(
        "Bars",
        r#"{"size":[100,100],"on_screen":true,"elements":[
            {"type":"bar","name":"Health","rect":[0,0,100,10],"text":"{player.health}","full":"{player.max_health}"},
            {"type":"bar","name":"Rage","rect":[0,20,100,10],"text":"{param.rage}","full":"8"}],"params":{"rage":"2"}}"#,
        "",
    );
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}},{bar}],
            "things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"type":"playerstart","primary":true}}}}]}}"#
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    s.tick_on(&mut w);
    let levels = |s: &mut PlaySession, w: &World| s.screen_guis(w, 0)[0].views.iter().map(|v| v.level).collect::<Vec<_>>();
    assert_eq!(levels(&mut s, &w), [1000, 250]);
    s.players.vitals.health = 40.0;
    s.tick_on(&mut w);
    assert_eq!(levels(&mut s, &w), [400, 250]);
    // From a wire.
    let fio_world::ObjectRef::Brush(h) = s.screen_guis(&w, 0)[0].carrier else { panic!() };
    let mut l = w.brushes.record(h).unwrap().get("gui_faces").unwrap().get("north").unwrap().as_object().unwrap().clone();
    assert!(gui::apply_input(&mut l, "setguitext", "Rage,6"));
    assert_eq!(gui::resolve(&l, &gui::NoLookup)[1].level, 750);
}

/// A game's own menu is never lost: Escape puts it away and brings it back.
#[test]
fn escape_opens_the_one_that_asks_for_it() {
    // One that does not ask stays away.
    let (_, s) = play(1, POINTER);
    assert!(!s.escape_opens_gui(0) && !s.has_own_menu());
    // Nor can one without a pointer: Escape could not put it away again.
    let (_, s) = play(1, r#","escape_opens":true"#);
    assert!(!s.escape_opens_gui(0));
    let (mut w, mut s) = play(1, r#","takes_pointer":true,"escape_opens":true"#);
    for _ in 0..3 {
        assert!(s.escape_opens_gui(0) && !s.close_screen_gui(0));
        s.open_screen_gui(0);
        s.tick_on(&mut w);
        s.tick_on(&mut w);
        assert_eq!(log(&mut s, &w, 0)[0], "shown");
        assert!(s.gui_holds_player() && !s.escape_opens_gui(0) && s.has_own_menu());
        assert!(s.close_screen_gui(0));
        s.tick_on(&mut w);
        s.tick_on(&mut w);
        assert_eq!(log(&mut s, &w, 0)[0], "hidden");
        assert!(!s.gui_holds_player());
    }
}

/// A menu with a slider, one of the player's own volume, and three buttons
/// of which one is chosen; and what each says goes to the log.
fn with_sliders() -> (World, PlaySession) {
    let log = carrier(
        "Log",
        r#"{"size":[400,100],"on_screen":true,"screen_anchor":"top","elements":[
            {"type":"text","name":"said","rect":[0,0,400,50],"text":""}]}"#,
        "",
    );
    let menu = carrier(
        "Menu",
        r#"{"size":[200,200],"on_screen":true,"screen_size":0.5,"takes_pointer":true,"elements":[
            {"type":"bar","name":"Bots","rect":[0,0,200,20],"text":"2","full":"8","dragged":true,"step":1},
            {"type":"bar","name":"Music","rect":[0,40,200,20],"text":"{options.music}","dragged":true,"step":5,"option":"music"},
            {"type":"button","name":"Easy","rect":[0,100,50,50],"text":"Easy","group":"Skill","chosen":true},
            {"type":"button","name":"Hard","rect":[60,100,50,50],"text":"Hard","group":"Skill"},
            {"type":"button","name":"Other","rect":[120,100,50,50],"text":"Other","group":"Else","chosen":true}]}"#,
        &[
            wire("OnBotsChange", "Log", "SetGuiText", "said,{value}"),
            wire("OnGuiScroll", "Log", "SetGuiText", "said,wheel {value}"),
        ]
        .join(","),
    );
    let doc = format!(
        r#"{{"version":5,"brushes":[{{"pos":[0,-8,0],"size":[8192,16,8192],"id":"floor"}},{log},{menu}],
            "things":[{{"type":"playerstart","pos":[0,48,0],"properties":{{"type":"playerstart","name":"Start","id":"start","primary":true}}}}]}}"#
    );
    let mut w = World::from_level(&fio_json::parse(&doc).unwrap()).unwrap();
    let mut s = PlaySession::start(&mut w).unwrap();
    s.set_gui_view(0, ViewShape { aspect: 2.0, height_px: 100.0, ..Default::default() });
    s.tick_on(&mut w);
    (w, s)
}

/// What the key `key` of the element `name` of the GUI `brush` is now.
fn of(w: &World, brush: usize, name: &str, key: &str) -> Option<Value> {
    let layout = gui::layout_for(&w.brushes.records[brush], "north").unwrap();
    let is = |e: &&Value| e.get("name").and_then(Value::as_str) == Some(name);
    gui::elements(layout).iter().find(is).unwrap().get(key).cloned()
}

fn text(w: &World, brush: usize, name: &str) -> String {
    of(w, brush, name, "text").unwrap().as_str().unwrap().into()
}

/// Where the point (`x`, `y`) of the menu's canvas is on the view.
fn on_view(x: f64, y: f64) -> (f64, f64) {
    ((x / 200.0 - 0.5) * 0.5, 0.25 + y / 200.0 * 0.5)
}

#[test]
fn a_slider_is_pressed_dragged_and_moved_by_the_arrow_keys() {
    let (mut w, mut s) = with_sliders();
    const MENU: usize = 2;
    let to = |s: &mut PlaySession, w: &mut World, x: f64, y: f64, held: bool| {
        s.point_at_gui(0, Some(on_view(x, y)), held);
        s.tick_on(w);
        s.tick_on(w);
        s.tick_on(w);
        (text(w, MENU, "Bots"), text(w, 1, "said"))
    };
    let is = |n: &str| (n.to_string(), n.to_string());
    // Over it, nothing yet; a press sets it, and says so once.
    assert_eq!(to(&mut s, &mut w, 100.0, 10.0, false), ("2".into(), "".into()));
    assert!(s.click());
    assert_eq!(to(&mut s, &mut w, 100.0, 10.0, true), is("4"));
    // Held, it goes along, past its end too and off it.
    assert_eq!(to(&mut s, &mut w, 150.0, 10.0, true), is("6"));
    assert_eq!(to(&mut s, &mut w, 400.0, 90.0, true), is("8"));
    assert_eq!(to(&mut s, &mut w, 0.0, 90.0, true), is("0"));
    // Let go, it stays.
    assert_eq!(to(&mut s, &mut w, 100.0, 10.0, false), is("0"));
    s.arrow_in_gui(0, (1, 0));
    s.arrow_in_gui(0, (1, 0));
    assert_eq!(to(&mut s, &mut w, 100.0, 10.0, false), is("2"));
    // A wire sets it as well; and so may a press by name.
    s.fire_input(&mut w, "Menu", "SetGuiText", "Bots,5");
    assert_eq!(text(&w, MENU, "Bots"), "5");
    s.fire_input(&mut w, "Menu", "PressElement", "Bots,7");
    assert_eq!(to(&mut s, &mut w, 100.0, 199.0, false), is("7"));
}

#[test]
fn the_wheel_over_a_menu_is_told_in_notches_down() {
    let (mut w, mut s) = with_sliders();
    let mut to = |at: (f64, f64), notches: &[i32]| {
        s.fire_input(&mut w, "Log", "SetGuiText", "said,nothing");
        s.point_at_gui(0, Some(at), false);
        s.tick_on(&mut w);
        notches.iter().for_each(|n| s.scroll_in_gui(0, *n));
        (0..3).for_each(|_| s.tick_on(&mut w));
        text(&w, 1, "said")
    };
    assert_eq!(to(on_view(100.0, 190.0), &[1, 2]), "wheel 3");
    assert_eq!(to(on_view(100.0, 190.0), &[-1]), "wheel -1");
    assert_eq!(to(on_view(100.0, 190.0), &[]), "nothing");
    // Beside it there is nothing to turn.
    assert_eq!(to(on_view(260.0, 190.0), &[1]), "nothing");
}

#[test]
fn a_volume_s_slider_only_asks_and_only_by_the_player_s_hand() {
    let (mut w, mut s) = with_sliders();
    let asked = |s: &mut PlaySession| std::mem::take(&mut s.players[0].gui.options_pressed);
    s.point_at_gui(0, Some(on_view(100.0, 50.0)), false);
    s.tick_on(&mut w);
    s.tick_on(&mut w);
    assert!(s.click());
    s.point_at_gui(0, Some(on_view(100.0, 50.0)), true);
    s.tick_on(&mut w);
    s.tick_on(&mut w);
    let all = asked(&mut s);
    assert!(!all.is_empty() && all.iter().all(|a| a == "music 50"), "{all:?}");
    assert_eq!(text(&w, 2, "Music"), "{options.music}");
    s.point_at_gui(0, None, false);
    s.tick_on(&mut w);
    asked(&mut s);
    s.fire_input(&mut w, "Menu", "PressElement", "Music,20");
    s.tick_on(&mut w);
    assert_eq!(asked(&mut s), Vec::<String>::new());
    assert_eq!(text(&w, 2, "Music"), "{options.music}");
}

#[test]
fn one_button_of_a_group_is_chosen_and_an_element_is_put_elsewhere() {
    let (mut w, mut s) = with_sliders();
    let chosen = |w: &World| ["Easy", "Hard", "Other"].map(|n| of(w, 2, n, "chosen") == Some(Value::Bool(true)));
    assert_eq!(chosen(&w), [true, false, true]);
    s.point_at_gui(0, Some(on_view(80.0, 120.0)), false);
    s.tick_on(&mut w);
    s.tick_on(&mut w);
    assert!(s.click());
    s.tick_on(&mut w);
    assert_eq!(chosen(&w), [false, true, true]);
    s.fire_input(&mut w, "Menu", "ChooseCharacter", "Easy");
    assert_eq!(chosen(&w), [true, false, true]);
    let rect = |w: &World| gui::element_rect(gui::elements(gui::layout_for(&w.brushes.records[2], "north").unwrap())[2].as_object().unwrap());
    s.fire_input(&mut w, "Menu", "MoveElement", "Easy,7,9");
    assert_eq!(rect(&w), (7.0, 9.0, 50.0, 50.0));
    s.fire_input(&mut w, "Menu", "MoveElement", "Easy,1,2,30,40");
    assert_eq!(rect(&w), (1.0, 2.0, 30.0, 40.0));
    for wrong in ["Easy", "Easy,x,2", "Easy,1", "Nobody,1,2", "Easy,1e999,2"] {
        s.fire_input(&mut w, "Menu", "MoveElement", wrong);
    }
    assert_eq!(rect(&w), (1.0, 2.0, 30.0, 40.0));
}

/// `@!player2 `: a text, a place and what is shown are one player's own,
/// until the same is said for everybody.
#[test]
fn one_player_has_an_element_of_their_own() {
    let (mut w, mut s) = play(3, "");
    let third = s.players[2].id;
    let say = |s: &mut PlaySession, w: &mut World, input: &str, what: &str| s.fire_input(w, "Log", input, what);
    say(&mut s, &mut w, "SetGuiText", "said,all");
    say(&mut s, &mut w, "SetGuiText", "@!player2 said,you, two");
    let said = |s: &mut PlaySession, w: &World| [0, 1, 2].map(|p| log(s, w, p)[0].clone());
    assert_eq!(said(&mut s, &w), ["all", "you, two", "all"]);
    say(&mut s, &mut w, "MoveElement", "@!player2 said,0,10,300,40");
    say(&mut s, &mut w, "HideElement", "@!player said");
    let rect = |s: &mut PlaySession, w: &World, p: usize| {
        gui::elements(&s.screen_guis(w, p)[0].layout)[0].get("rect").unwrap().as_array().unwrap()[1].as_f64()
    };
    assert_eq!([0, 1, 2].map(|p| rect(&mut s, &w, p)), [Some(0.0), Some(10.0), Some(0.0)]);
    let shown = |s: &mut PlaySession, w: &World| [0, 1, 2].map(|p| s.screen_guis(w, p)[0].views[0].shown);
    assert_eq!(shown(&mut s, &w), [false, true, true]);

    // Nobody of that name, nothing of that name, and no word at all.
    say(&mut s, &mut w, "SetGuiText", "@!player9 said,nine");
    say(&mut s, &mut w, "SetGuiText", "@!player2 none,x");
    say(&mut s, &mut w, "SetGuiText", "@ said,x");
    assert_eq!(said(&mut s, &w)[1], "you, two");

    // A save has it.
    let save = s.capture_save(&w, "m", "");
    let plan = fio_format::savegame::plan(save, None, "m", false).unwrap();
    let (mut w2, mut s2) = play(3, "");
    s2.restore_save(&mut w2, plan);
    assert_eq!(said(&mut s2, &w2)[1..], ["you, two", "all"]);
    assert_eq!(shown(&mut s2, &w2), [false, true, true]);

    // What is said for everybody takes the text back, and only that.
    say(&mut s, &mut w, "SetGuiText", "said,all again");
    assert_eq!(said(&mut s, &w)[1], "all again");
    assert_eq!((rect(&mut s, &w, 1), shown(&mut s, &w)), (Some(10.0), [false, true, true]));

    // Who goes takes it along: the next at that place has none of it.
    say(&mut s, &mut w, "SetGuiText", "@!player2 said,two");
    say(&mut s, &mut w, "SetGuiText", &format!("@!player{third} said,three"));
    assert!(s.remove_player(&mut w, 1));
    assert_eq!([0, 1].map(|p| log(&mut s, &w, p)[0].clone()), ["all again", "three"]);
    assert_eq!(rect(&mut s, &w, 1), Some(0.0));
}

/// `GuiFor`: for the others it is not there, whoever turns it on, and their
/// Escape does not open it.
#[test]
fn a_gui_is_kept_to_some_players() {
    let (mut w, mut s) = play(2, r#","takes_pointer":true,"escape_opens":true"#);
    s.fire_input(&mut w, "Menu", "GuiFor", "!player");
    assert!(s.escape_opens_gui(0));
    s.tick_on(&mut w);
    assert!(s.escape_opens_gui(0) && !s.escape_opens_gui(1));
    s.fire_input(&mut w, "Menu", "GuiOn", "");
    s.tick_on(&mut w);
    assert_eq!(names(&mut s, &w, 0), ["Log", "Menu"]);
    assert_eq!(names(&mut s, &w, 1), ["Log"]);
    assert!(s.players[0].gui.holds_player() && !s.players[1].gui.holds_player());
    // The one it is for puts it away, and the other cannot bring it back.
    s.close_screen_gui(0);
    s.tick_on(&mut w);
    s.open_screen_gui(1);
    s.tick_on(&mut w);
    assert_eq!(names(&mut s, &w, 0), ["Log"]);
    s.fire_input(&mut w, "Menu", "GuiFor", "");
    s.fire_input(&mut w, "Menu", "GuiOn", "");
    s.tick_on(&mut w);
    assert_eq!(names(&mut s, &w, 1), ["Log", "Menu"]);
}

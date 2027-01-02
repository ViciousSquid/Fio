//! The package `sdk/examples/multiplayer`, played as `example_game_tests.rs` plays
//! the smaller example: its three arenas, its three modes, its menu, and the
//! way from one arena to another.

use std::path::{Path, PathBuf};

use crate::example_game_tests::{
    command, everything, example, folder, key, on_screen, package_of, play, run, said, state,
};
use crate::files_tests::one_package;
use crate::net_ui::Wish;
use crate::App;
use fio_app::pause_menu::Act;
use fio_format::package_session::PackageSession;
use fio_json::Value;
use fio_world::ObjectRef;
use winit::keyboard::{KeyCode, ModifiersState};

const SECOND: usize = 60;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Row {
    pub name: String,
    pub bot: bool,
    team: usize,
    frags: i32,
    pub deaths: i32,
    captures: i32,
    pub out: bool,
    pub at: [f64; 3],
}

pub(crate) fn rows(a: &mut App) -> Vec<Row> {
    let state = state(a);
    let row = |l: &str| {
        let w: Vec<&str> = l.split('\t').collect();
        let n = |i: usize| w[i].parse::<f64>().unwrap();
        Row {
            name: w[17].trim_end().into(),
            bot: w[1] == "1",
            team: n(2) as usize,
            frags: n(3) as i32,
            deaths: n(4) as i32,
            captures: n(5) as i32,
            out: w[6] == "1",
            at: [n(13), n(14), n(15)],
        }
    };
    state
        .lines()
        .filter_map(|l| l.strip_prefix("fighter\t"))
        .map(row)
        .collect()
}

fn row(a: &mut App, name: &str) -> Row {
    rows(a).into_iter().find(|r| r.name == name).unwrap()
}

/// The game, exported from `map` in a Fio that has their pictures, with these rules, and in Play.
fn package(dir: &Path, map: &str, rules: &[(&str, &str)]) -> App {
    // As it is, it is the one Fio ships that is played.
    let file = match (map, rules) {
        ("DM_Retro", []) => shipped(),
        _ => whole(dir, map, rules),
    };
    play(dir, &file)
}

/// Multiplayer, the first of the extensions that come with Fio.
fn shipped() -> PathBuf {
    fio_sim::assets::default_project_root().join("packages/Multiplayer.fiopak")
}

pub(crate) fn whole(dir: &Path, map: &str, rules: &[(&str, &str)]) -> PathBuf {
    whole_with(dir, map, rules, |_| {})
}

/// A small arena of the tests' own, called courtyard: open and flat, where
/// everything is near. It was the game's first, and is not in it any more.
fn courtyard(project: &Path) {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/multiplayer");
    for (file, to) in [
        ("courtyard.json", "maps/courtyard.json"),
        ("courtyard_navigation.json", "navigation/courtyard.json"),
    ] {
        std::fs::copy(from.join(file), project.join(to)).unwrap();
    }
    let arenas = project.join("game/data/arenas.txt");
    let known = std::fs::read_to_string(&arenas).unwrap() + "courtyard free 4 Courtyard: Open\n";
    std::fs::write(arenas, known).unwrap();
}

fn whole_with(
    dir: &Path,
    map: &str,
    rules: &[(&str, &str)],
    change: impl FnOnce(&Path),
) -> PathBuf {
    let changed = |project: &Path| {
        if map == "courtyard" {
            courtyard(project);
        }
        change(project);
    };
    for from in [
        "assets/sprites/multiplayer",
        "assets/sprites/multiplayer/count",
        "assets/sprites/multiplayer/rage_count",
        "assets/sounds/multiplayer",
        "assets/textures/multiplayer",
        "assets/textures/multiplayer/ringworld",
        "assets/backgrounds",
    ] {
        let to = dir.join("Fio").join(from);
        std::fs::create_dir_all(&to).unwrap();
        let files = std::fs::read_dir(example("multiplayer").join(from)).unwrap();
        for f in files.flatten().filter(|f| f.path().is_file()) {
            std::fs::copy(f.path(), to.join(f.file_name())).unwrap();
        }
    }
    // (The match begins at once, unless it is the package as it is.)
    let mut rules = rules.to_vec();
    if (map == "courtyard" || !rules.is_empty()) && !rules.iter().any(|r| r.0 == "countdown") {
        rules.push(("countdown", "0"));
    }
    crate::example_game_tests::package_with(dir, "multiplayer", map, &rules, changed)
}

/// The match straight away, with nobody else in it and no end to it.
const ALONE: [(&str, &str); 4] = [
    ("menu", "no"),
    ("bots", "0"),
    ("time_limit", "0"),
    ("mixed", "no"),
];

fn alone(mode: &'static str) -> Vec<(&'static str, &'static str)> {
    [&ALONE[..], &[("mode", mode)]].concat()
}

fn named(a: &App, name: &str) -> ObjectRef {
    let w = &a.ed.world;
    let is = |p: Option<&fio_json::Value>| p.and_then(|n| n.as_str()) == Some(name);
    let thing = (0..w.things.len()).find(|&r| is(w.things.props[r].get("name")));
    match thing {
        Some(r) => ObjectRef::Thing(w.things.handle(r)),
        None => ObjectRef::Brush(
            w.brushes.handle(
                (0..w.brushes.len())
                    .find(|&r| is(w.brushes.records[r].get("name")))
                    .expect(name),
            ),
        ),
    }
}

/// Where a thing of the map is, and whether it is there to be seen.
fn thing(a: &App, name: &str) -> ([f64; 3], bool) {
    let ObjectRef::Thing(h) = named(a, name) else {
        panic!("{name} is no thing")
    };
    let (t, r) = (&a.ed.world.things, a.ed.world.things.row(h).unwrap());
    (t.pos[r].to_array(), !t.hidden(r))
}

/// Which arena this is, by its own word.
pub(crate) fn arena(a: &App) -> String {
    let ObjectRef::Thing(h) = named(a, "Match") else {
        panic!()
    };
    let t = &a.ed.world.things;
    t.props[t.row(h).unwrap()]
        .get("arena")
        .and_then(|v| v.as_str())
        .unwrap()
        .into()
}

/// Escape, as a frame of the app takes it.
fn escape(a: &mut App) {
    a.gui_play.read(a.session.as_ref().unwrap());
    assert!(a.app_key(KeyCode::Escape, false));
    a.gui_play.feed(a.session.as_mut().unwrap(), None, 60.0);
    run(a, 3);
}

/// Fio's pause menu is what Escape opens, with a button for the game's own
/// menu, and only ever one of the two is up (the owner, 2026-12-30).
#[test]
fn escape_pauses_and_the_games_menu_is_a_button_there() {
    let _one = one_package();
    let dir = folder("multiplayer-escape");
    let mut a = package(&dir, "courtyard", &[]);
    run(&mut a, 5);
    let up = |a: &App| a.session.as_ref().unwrap().players[0].gui.pointer.is_some();
    // Its first screen is as it was, and Escape puts it away.
    assert!(up(&a) && a.pause.is_none());
    escape(&mut a);
    assert!(!up(&a) && a.pause.is_none());
    let title = a.package.as_ref().unwrap().title.clone();
    for _ in 0..3 {
        escape(&mut a);
        assert!(!up(&a) && a.pause.is_some(), "the pause menu alone");
        let rows = &a.pause.as_ref().unwrap().page().items;
        let row = rows.iter().position(|r| r.label == title).unwrap();
        let act = a.pause.as_mut().unwrap().activate(Some(row)).unwrap();
        a.pause_act(act);
        a.gui_play.feed(a.session.as_mut().unwrap(), None, 60.0);
        run(&mut a, 3);
        assert!(up(&a) && a.pause.is_none(), "the game's alone");
        escape(&mut a);
        assert!(!up(&a) && a.pause.is_none());
    }
    // Its own button to Fio's menu, and Shift+Escape, open that over it.
    escape(&mut a);
    a.pause_act(Act::GameMenu);
    a.gui_play.feed(a.session.as_mut().unwrap(), None, 60.0);
    run(&mut a, 3);
    press(&mut a, "Settings");
    press(&mut a, "Leave");
    a.take_options();
    assert!(a.pause.is_some());
    escape(&mut a);
    assert!(up(&a) && a.pause.is_none(), "it is as it was");
    a.mods = ModifiersState::SHIFT;
    escape(&mut a);
    assert!(a.pause.is_some());
    std::fs::remove_dir_all(dir).unwrap();
}

/// The same while the ticks run on their own thread, as they do whenever a
/// key is pressed in a real window.
#[test]
fn escape_shows_the_games_button_while_the_ticks_are_away() {
    let _one = one_package();
    let dir = folder("multiplayer-escape-away");
    let mut a = package(&dir, "courtyard", &[("menu", "no")]);
    let title = a.package.as_ref().unwrap().title.clone();
    frames(&mut a, 30);
    a.play_frame(1.0 / 60.0 + 1e-10);
    assert!(a.session.is_none() && a.playing(), "the ticks are away");
    assert!(a.app_key(KeyCode::Escape, false));
    let rows = a.pause.as_ref().expect("the pause menu").page().items.iter();
    let rows: Vec<_> = rows.map(|r| r.label.clone()).collect();
    assert!(rows.contains(&title), "{rows:?}");
    a.sim_home();
    std::fs::remove_dir_all(dir).unwrap();
}

/// Under the pause menu the game's own is not drawn.
#[test]
fn the_games_menu_is_not_seen_under_the_pause_menu() {
    let _one = one_package();
    let dir = folder("multiplayer-under");
    let mut a = package(&dir, "courtyard", &[]);
    run(&mut a, 5);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1280.0, 720.0));
    let mut shapes = |paused: bool| {
        a.gui_over.read(a.session.as_mut(), &a.ed.world);
        a.gui_over.paused = paused;
        let (ctx, root) = (a.egui_ctx.clone(), a.root.clone());
        let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| a.gui_over.draw(ui.painter(), 0, screen, &root));
        out.textures_delta.clear();
        out.shapes.len()
    };
    let (seen, under) = (shapes(false), shapes(true));
    assert!(under < seen, "{under} of {seen}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// The pointer goes to a button of the menu, and presses it.
pub(crate) fn press(a: &mut App, button: &str) {
    press_at(a, button, 0.5);
}

/// The same `along` its width: 0 is its left end, and 1 its right.
pub(crate) fn press_at(a: &mut App, button: &str, along: f64) {
    let carrier = named(a, "Menu");
    let w = &a.ed.world;
    let s = a.session.as_mut().unwrap();
    let aspect = s.players[0].gui.view.aspect;
    let guis = s.screen_guis(w, 0);
    let gui = guis
        .iter()
        .find(|g| g.carrier == carrier)
        .expect("the menu is up");
    let elements = gui
        .layout
        .get("elements")
        .and_then(|e| e.as_array())
        .unwrap();
    let e = elements
        .iter()
        .find(|e| e.get("name").and_then(|n| n.as_str()) == Some(button))
        .expect(button);
    let rect: Vec<f64> = e
        .get("rect")
        .and_then(|r| r.as_array())
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    let [x, y, wide, high] = fio_sim::gui_on_screen::place(&gui.layout, aspect);
    let (cw, ch) = fio_sim::gui::canvas_size(&gui.layout);
    let at = (
        x + wide * (rect[0] + rect[2] * along) / cw as f64 - aspect / 2.0,
        y + high * (rect[1] + rect[3] / 2.0) / ch as f64,
    );
    s.players[0].gui.pointer = Some(at);
    run(a, 2);
    assert!(a.session.as_mut().unwrap().click());
    run(a, 3);
}

pub(crate) fn tap(a: &mut App, k: KeyCode) {
    key(a, k, true);
    key(a, k, false);
}

fn go(a: &mut App, who: &str, [x, y, z]: [f64; 3]) {
    command(a, &format!("setpos {who} {x} {y} {z}"));
    run(a, 3);
}

/// A package has every arena, whichever it is made from, and what they
/// need that not every Fio has.
#[test]
fn the_package_has_every_arena_and_what_it_needs() {
    let _one = one_package();
    let dir = folder("multiplayer-whole");
    for map in ["DM_Retro", "CTF_Fortress"] {
        let names = PackageSession::open(&whole(&dir, map, &[])).unwrap().names;
        for arena in ["DM_Retro", "crossfire", "CTF_Fortress"] {
            assert!(names.contains(&*format!("maps/{arena}.json")), "{names:?}");
            assert!(
                names.contains(&*format!("navigation/{arena}.json")),
                "{names:?}"
            );
        }
        for file in [
            "game/game.wasm",
            "assets/textures/multiplayer/frame.png",
            "game/data/match.txt",
            "game/data/arenas.txt",
            // (Those only the code names.)
            "assets/sounds/multiplayer/flag_taken.mp3",
            "assets/sounds/multiplayer/buzzer.ogg",
            "assets/sounds/multiplayer/male_321.mp3",
            "assets/sounds/multiplayer/female_orange_scores.mp3",
        ] {
            assert!(names.contains(file), "{names:?}");
        }
        for team in ["red", "blue"] {
            assert!(
                names.contains(&*format!("assets/sprites/multiplayer/{team}_flag.png")),
                "{names:?}"
            );
        }
        assert!(
            !names
                .iter()
                .any(|n| n.ends_with(".rs") || n.ends_with(".toml")),
            "{names:?}"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// From wherever somebody may be, a bot gets to every other place that
/// matters, and back: by the links as they go, down a ledge but not up it.
#[test]
fn bots_can_get_everywhere_in_every_arena() {
    use fio_nav::distance;
    for map in ["crossfire", "CTF_Fortress"] {
        let file = example("multiplayer").join(format!("maps/{map}.json"));
        let doc = fio_json::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let w = fio_world::World::from_level(&doc).unwrap();
        let nav =
            fio_nav::load_file(&example("multiplayer").join(format!("navigation/{map}.json")))
                .unwrap();
        let scene = fio_nav::Scene::of(&w, None);
        let found = fio_nav::suggest(&nav, &scene, &[], &[]);
        assert!(
            found.is_empty(),
            "{map}: {:?}",
            found.iter().map(|s| &s.title).collect::<Vec<_>>()
        );
        // On foot and in the air; in space there are only flyers.
        let flyers_only = map == "CTF_Fortress";
        assert_eq!(nav.meshes.len(), if flyers_only { 1 } else { 2 });
        for mesh in &nav.meshes {
            for l in &mesh.links {
                assert!(scene.link_works(mesh, l), "{map}, {}: {l:?}", mesh.name);
            }
            for back in [false, true] {
                let mut seen = std::collections::HashSet::from([&*mesh.nodes[0].id]);
                loop {
                    let had = seen.len();
                    for l in &mesh.links {
                        let (a, b) = if back { (&*l.b, &*l.a) } else { (&*l.a, &*l.b) };
                        if seen.contains(a) || (!l.one_way && seen.contains(b)) {
                            seen.extend([a, b]);
                        }
                    }
                    if seen.len() == had {
                        break;
                    }
                }
                assert_eq!(seen.len(), mesh.nodes.len(), "{map}, {}", mesh.name);
            }
            for r in 0..w.things.len() {
                let up = match &*w.things.kind[r] {
                    "playerstart" => 100.0,
                    "prop_physics"
                        if w.things.props[r].get("collect_enabled")
                            == Some(&fio_json::Value::Bool(true)) =>
                    {
                        50.0
                    }
                    "prop_physics" => 64.0,
                    _ => continue,
                };
                let [x, y, z] = w.things.pos[r].to_array();
                let floor = [x, y - up, z];
                let name = w.things.props[r].get("name");
                assert!(
                    scene.stands(floor, 64.0, 96.0, 18.0),
                    "{map}: no room at {name:?}"
                );
                assert_eq!(
                    scene.floor(floor, 18.0),
                    Some(y - up),
                    "{map}: {name:?} is not on the floor"
                );
                let near = |n: &&fio_nav::Node| {
                    distance(n.pos, floor) < 700.0
                        && scene.fits(mesh, floor, n.pos)
                        && scene.fits(mesh, n.pos, floor)
                };
                assert!(
                    mesh.nodes.iter().any(|n| near(&n)),
                    "{map}: no way to {name:?}"
                );
            }
        }
    }
}

/// `packages/Multiplayer.fiopak` is what the example is now: when this fails,
/// export it again.
#[test]
fn the_package_in_packages_is_up_to_date() {
    let _one = one_package();
    let dir = folder("multiplayer-shipped");
    // (DM Retro is furnished with it, and a theme can be taken away: the
    // package takes what it uses of one along.)
    let theme = "assets/theme_1970s.fiopak";
    std::fs::create_dir_all(dir.join("Fio/assets")).unwrap();
    std::fs::copy(
        fio_sim::assets::default_project_root().join(theme),
        dir.join("Fio").join(theme),
    )
    .unwrap();
    let new = PackageSession::open(&whole(&dir, "DM_Retro", &[])).unwrap();
    let shipped = PackageSession::open(&shipped()).unwrap();
    assert_eq!(shipped.names, new.names);
    for name in new.names.iter().filter(|n| *n != "metadata.json") {
        let same = shipped.read(name).unwrap() == new.read(name).unwrap();
        assert!(
            same,
            "{name} is another: export packages/Multiplayer.fiopak again"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Fio finds the game where it is shipped, in the project's `packages`: in
/// the Asset Browser's Packages list and where Play Game Package begins. It
/// plays from there as it is, and nothing of it is copied to `assets`.
#[test]
fn it_plays_from_the_packages_folder() {
    let _one = one_package();
    let dir = folder("multiplayer-packages");
    let mut a = crate::example_game_tests::app(&dir, None);
    let packages = a.root.join("packages");
    let file = packages.join("Multiplayer.fiopak");
    std::fs::create_dir_all(&packages).unwrap();
    std::fs::copy(shipped(), &file).unwrap();
    let assets = files_below(&a.root.join("assets")).len();

    let listed = fio_app::asset_browser::files_in(&[packages.clone()], true);
    assert_eq!(listed, [file.clone()]);
    a.ask_package();
    let crate::ui::Dialog::File(d, _) = &a.ui.dialog else {
        panic!()
    };
    assert_eq!(d.begins_in(), packages);
    // The button above the list shows the packages, and a double click in
    // the list plays one, as the mouse does it.
    a.ui.dialog = crate::ui::Dialog::None;
    assert!(!a.ui.assets.maps_packages, "it begins with the maps");
    let ctx = egui::Context::default();
    let rest = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(300.0, 200.0));
    let (switch, row) = (egui::pos2(40.0, 10.0), egui::pos2(40.0, 42.0));
    let presses = [None, None, Some(true), Some(false)].map(|p| (switch, p));
    let twice = [None, Some(true), Some(false), Some(true), Some(false)].map(|p| (row, p));
    for (n, (pos, pressed)) in presses.into_iter().chain(twice).enumerate() {
        assert!(a.package.is_none(), "only by the second click");
        assert_eq!(a.ui.assets.maps_packages, n >= presses.len());
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let input = egui::RawInput {
            screen_rect: Some(rest),
            // (The first click is not one of the two.)
            time: Some(n as f64 * 0.05 + if n < presses.len() { 0.0 } else { 2.0 }),
            events: std::iter::once(egui::Event::PointerMoved(pos))
                .chain(pressed.map(button))
                .collect(),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| a.maps_tab(ui, rest));
        out.textures_delta.clear();
    }
    let played = a.package.as_ref().map(|p| p.path.clone());
    assert_eq!(played, Some(file), "{}", a.ui.status);
    if !a.playing() {
        a.toggle_play();
    }
    run(&mut a, 5);
    assert_eq!(on_screen(&mut a, "Menu", "Host").as_deref(), Some("START"));
    assert_eq!(files_below(&a.root.join("assets")).len(), assets);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Nobody is offered to save or load a match (the owner): not before it, not
/// in it. What a match is made of can still be kept, as a guest needs it.
#[test]
fn no_menu_offers_to_save_or_load_a_match() {
    let _one = one_package();
    let dir = folder("multiplayer-no-saves");
    let mut a = package(&dir, "DM_Retro", &[]);
    run(&mut a, 10);
    let rows = |a: &mut App| -> Vec<String> {
        a.open_pause();
        let rows = a.pause.as_ref().unwrap().page().items.iter();
        let rows = rows.map(|i| i.label.clone()).collect();
        a.close_pause();
        rows
    };
    let all = ["Resume", "Multiplayer", "Options", "Exit to Editor"];
    assert_eq!(rows(&mut a), all);
    press(&mut a, "Host");
    press(&mut a, "Next");
    press(&mut a, "Play");
    run(&mut a, 60);
    assert_eq!(rows(&mut a), all);
    command(&mut a, "save kept");
    a.poll_saves(true);
    let was = everything(&mut a);
    run(&mut a, 3 * SECOND);
    assert_ne!(everything(&mut a), was);
    command(&mut a, "load kept");
    a.poll_saves(true);
    assert_eq!(everything(&mut a), was);
    std::fs::remove_dir_all(dir).unwrap();
}

/// The menu's row of that title: `Mode`.
fn row_at(a: &mut App, title: &str) -> Option<&'static str> {
    let rows = [
        "Game", "Humans", "Arena", "Mode", "Side", "Bots", "Kinds", "Skill", "Limit", "Time",
    ];
    let mut rows = rows.into_iter();
    rows.find(|r| on_screen(a, "Menu", &format!("{r}Label")).as_deref() == Some(title))
}

/// The buttons of the row `row` that are shown, and which is chosen.
fn picks(a: &mut App, row: &str) -> (Vec<String>, usize) {
    let shown = |n| on_screen(a, "Menu", &format!("{row}{n}"));
    let all: Vec<String> = (1..=5).map_while(shown).collect();
    let carrier = named(a, "Menu");
    let s = a.session.as_mut().unwrap();
    let guis = s.screen_guis(&a.ed.world, 0);
    let g = guis.iter().find(|g| g.carrier == carrier).unwrap();
    let elements = g.layout.get("elements").and_then(|e| e.as_array()).unwrap();
    let chosen = |n: &usize| {
        let name = format!("{row}{}", n + 1);
        elements.iter().filter_map(|e| e.as_object()).any(|e| {
            e.get("name").and_then(|v| v.as_str()) == Some(&*name)
                && fio_sim::gui::flag(e, fio_sim::gui::CHOSEN, false)
        })
    };
    let at = (0..all.len()).find(chosen).unwrap_or(0);
    (all, at)
}

/// Whether the button `name` of the menu is the chosen one of its group.
pub(crate) fn is_chosen(a: &mut App, name: &str) -> bool {
    let carrier = named(a, "Menu");
    let s = a.session.as_mut().unwrap();
    let guis = s.screen_guis(&a.ed.world, 0);
    let g = guis.iter().find(|g| g.carrier == carrier).unwrap();
    let elements = g.layout.get("elements").and_then(|e| e.as_array()).unwrap();
    let is = |e: &&Value| e.get("name").and_then(|n| n.as_str()) == Some(name);
    let e = elements.iter().find(is).and_then(|e| e.as_object());
    e.is_some_and(|e| fio_sim::gui::flag(e, fio_sim::gui::CHOSEN, false))
}

/// How far along the slider `name` is, if it is shown: 0 to 1.
fn along(a: &mut App, name: &str) -> Option<f64> {
    let carrier = named(a, "Menu");
    let s = a.session.as_mut().unwrap();
    let guis = s.screen_guis(&a.ed.world, 0);
    let g = guis.iter().find(|g| g.carrier == carrier)?;
    let elements = g.layout.get("elements")?.as_array()?;
    let is = |e: &fio_json::Value| e.get("name").and_then(|n| n.as_str()) == Some(name);
    let view = &g.views[elements.iter().position(is)?];
    let full = f64::from(fio_sim::gui::BAR_STEPS);
    view.shown.then(|| f64::from(view.level) / full)
}

/// What it shows, if it is there.
pub(crate) fn set_to(a: &mut App, title: &str) -> Option<String> {
    let row = row_at(a, title)?;
    if let Some(slider) = on_screen(a, "Menu", &format!("{row}Value")) {
        return Some(slider);
    }
    // (The arena is a list that opens.)
    if row == "Arena" {
        return on_screen(a, "Menu", "ArenaPickName");
    }
    let (all, at) = picks(a, row);
    Some(all[at].clone())
}

/// On to the next thing the row can be, or back, round and round.
fn turn(a: &mut App, title: &str, way: &str) {
    let row = row_at(a, title).unwrap_or_else(|| panic!("no row {title}"));
    let by = |at: usize, all: usize| (at + if way == "More" { 1 } else { all - 1 }) % all;
    if let Some(at) = along(a, row) {
        let all = if row == "Bots" { 13 } else { 6 };
        let to = by((at * (all - 1) as f64).round() as usize, all);
        return press_at(a, row, 0.02 + 0.96 * to as f64 / (all - 1) as f64);
    }
    let (all, at) = picks(a, row);
    press(a, &format!("{row}{}", by(at, all.len()) + 1));
}

/// Chooses the arena called `name` from the menu's list.
pub(crate) fn choose_arena(a: &mut App, name: &str) {
    press(a, "ArenaPick");
    // (From the top, wherever it was left.)
    if on_screen(a, "Menu", "ArenaUp").is_some() {
        (0..4).for_each(|_| press(a, "ArenaUp"));
    }
    for _ in 0..4 {
        let is = |n: &usize| on_screen(a, "Menu", &format!("Arena{n}Name")).as_deref() == Some(name);
        if let Some(at) = (1..=6).find(is) {
            return press(a, &format!("Arena{at}"));
        }
        press(a, "ArenaDown");
    }
    panic!("no {name}");
}

/// All that the list of arenas has, from its beginning to its end.
pub(crate) fn arenas(a: &mut App) -> Vec<String> {
    let shown = |a: &mut App| -> Vec<String> {
        let name = |n| on_screen(a, "Menu", &format!("Arena{n}Name"));
        (1..=6).filter_map(name).collect()
    };
    press(a, "ArenaPick");
    let mut all = shown(a);
    // (More than six can be gone along.)
    if on_screen(a, "Menu", "ArenaDown").is_some() {
        (0..4).for_each(|_| press(a, "ArenaUp"));
        all = shown(a);
        for _ in 0..4 {
            press(a, "ArenaDown");
            let more = shown(a);
            all.extend(more.into_iter().filter(|n| !all.contains(n)).collect::<Vec<_>>());
        }
    }
    press(a, "ArenaPick");
    all
}

/// The menu comes first; what it is set to is what is played.
#[test]
fn a_match_is_set_up_in_the_menu() {
    let _one = one_package();
    let dir = folder("multiplayer-menu");
    let mut a = package(&dir, "courtyard", &[]);
    run(&mut a, SECOND);
    assert!(
        rows(&mut a).iter().all(|r| !r.bot || r.out),
        "nobody fights before the match"
    );
    assert_eq!(on_screen(&mut a, "Menu", "Host").as_deref(), Some("START"));
    assert_eq!(on_screen(&mut a, "Menu", "Join").as_deref(), Some("JOIN"));
    press(&mut a, "Host");
    // Only what means something for one player without teams.
    assert_eq!(set_to(&mut a, "GAME").as_deref(), Some("SINGLE PLAYER"));
    assert_eq!(set_to(&mut a, "YOUR TEAM"), None);
    assert_eq!(set_to(&mut a, "PLAYERS HERE"), None);
    assert_eq!(on_screen(&mut a, "Menu", "Networking"), None);
    // The line that says how things are does not show behind it.
    assert_eq!(on_screen(&mut a, "Status", "status"), None);
    assert_eq!(set_to(&mut a, "MODE").as_deref(), Some("DEATHMATCH"));
    assert_eq!(set_to(&mut a, "ARENA").as_deref(), Some("COURTYARD"));
    turn(&mut a, "MODE", "More");
    assert_eq!(set_to(&mut a, "MODE").as_deref(), Some("TEAM DEATHMATCH"));
    // The owner's: no end by frags, a quarter of an hour, ten captures.
    assert_eq!(set_to(&mut a, "SCORE TO WIN").as_deref(), Some("NO LIMIT"));
    assert_eq!(set_to(&mut a, "TIME LIMIT").as_deref(), Some("15 MIN"));
    turn(&mut a, "MODE", "More");
    assert_eq!(
        set_to(&mut a, "SCORE TO WIN").as_deref(),
        Some("10 CAPTURES")
    );
    turn(&mut a, "MODE", "Less");
    turn(&mut a, "BOTS", "Less");
    turn(&mut a, "BOTS", "Less");
    turn(&mut a, "YOUR TEAM", "More");
    for _ in 0..3 {
        turn(&mut a, "SCORE TO WIN", "More");
    }
    turn(&mut a, "BOT SKILL", "More");
    let shown: Vec<_> = ["BOTS", "YOUR TEAM", "SCORE TO WIN", "BOT SKILL"]
        .map(|r| set_to(&mut a, r).unwrap())
        .into();
    assert_eq!(shown, ["2", "AVOCADO", "15 FRAGS", "HARD"]);
    press(&mut a, "Next");
    press(&mut a, "Play");
    run(&mut a, 5);
    assert_eq!(set_to(&mut a, "MODE"), None);
    let here: Vec<(bool, usize)> = rows(&mut a)
        .iter()
        .filter(|r| !r.out)
        .map(|r| (r.bot, r.team))
        .collect();
    assert_eq!(here, [(true, 0), (true, 0), (false, 1)]);
    assert_eq!(
        on_screen(&mut a, "Clock", "leader").as_deref(),
        Some("First to 15")
    );
    let score = |a: &mut App| ["Score1", "Score2"].map(|e| on_screen(a, "Clock", e).unwrap());
    assert_eq!(score(&mut a), ["0", "0"]);

    // M brings it up again, over the match, and takes it away.
    tap(&mut a, KeyCode::KeyM);
    assert_eq!(set_to(&mut a, "BOTS").as_deref(), Some("2"));
    tap(&mut a, KeyCode::KeyM);
    assert_eq!(set_to(&mut a, "BOTS"), None);

    // The scores while Tab is down.
    key(&mut a, KeyCode::Tab, true);
    let board = |a: &mut App, e: &str| on_screen(a, "Board", e).unwrap();
    assert!(board(&mut a, "names").contains("You"));
    assert!(board(&mut a, "teams").contains("Avocado"));
    key(&mut a, KeyCode::Tab, false);
    assert_eq!(on_screen(&mut a, "Board", "names"), None);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Over a match the menu has a bot more and one fewer at once, spectating,
/// the settings with their tabs, and the way back to where it began.
#[test]
fn the_menu_over_a_match_changes_bots_and_ends_it() {
    let _one = one_package();
    let dir = folder("multiplayer-over");
    let mut a = package(&dir, "courtyard", &[("menu", "no"), ("bots", "3"), ("mode", "teams")]);
    run(&mut a, 5 * SECOND);
    let bots = |a: &mut App| rows(a).iter().filter(|r| r.bot && !r.out).count();
    let teams = |a: &mut App| {
        let all = rows(a);
        [0, 1].map(|t| all.iter().filter(|r| !r.out && r.team == t).count())
    };
    let up = |a: &mut App, element: &str| on_screen(a, "Menu", element);
    let open = |a: &mut App| {
        command(a, "fire Menu GuiOn");
        run(a, 3);
    };
    assert_eq!(bots(&mut a), 3);
    open(&mut a);
    press(&mut a, "AddBot");
    press(&mut a, "AddBot");
    run(&mut a, 5);
    assert_eq!((bots(&mut a), teams(&mut a)), (5, [3, 3]));
    assert!(up(&mut a, "Now").unwrap().ends_with("5 BOTS"));
    for left in [4, 3, 2, 1, 0, 0] {
        press(&mut a, "RemoveBot");
        run(&mut a, 2);
        assert_eq!(bots(&mut a), left);
        let [one, two] = teams(&mut a);
        assert!(one.abs_diff(two) < 2, "{one} and {two}");
    }
    // To watch there is to be a fight; and it goes on where it was.
    press(&mut a, "Spectate");
    run(&mut a, 5);
    assert_eq!((bots(&mut a), up(&mut a, "Resume")), (2, None));
    assert!(row(&mut a, "You").out);
    open(&mut a);
    assert_eq!(up(&mut a, "Spectate").as_deref(), Some("PLAY"));
    press(&mut a, "Spectate");
    run(&mut a, 5);
    assert!(!row(&mut a, "You").out);
    // Settings, and who one is, in the match.
    open(&mut a);
    press(&mut a, "MatchSettings");
    for tab in ["TabSettingsSound", "TabSoundGame", "TabGameCharacter"] {
        press(&mut a, tab);
    }
    let was = character(&a, "character");
    assert_eq!((up(&mut a, "Play"), up(&mut a, "CharacterBack")), (None, None));
    press(&mut a, "Look3");
    run(&mut a, 2);
    assert_ne!(character(&a, "character"), was);
    press(&mut a, "CharacterDone");
    assert!(up(&mut a, "Resume").is_some());
    // The end of it: nobody plays, and it can begin again.
    press(&mut a, "Exit");
    run(&mut a, 5);
    assert_eq!(up(&mut a, "Host").as_deref(), Some("START"));
    assert_eq!((up(&mut a, "Exit"), up(&mut a, "AddBot"), bots(&mut a)), (None, None, 0));
    run(&mut a, 3 * SECOND);
    assert_eq!(bots(&mut a), 0);
    press(&mut a, "Host");
    press(&mut a, "Next");
    assert!(up(&mut a, "Play").is_some() && up(&mut a, "CharacterDone").is_none());
    press(&mut a, "Play");
    run(&mut a, 5 * SECOND);
    assert_eq!(bots(&mut a), 2);
    assert!(rows(&mut a).iter().filter(|r| !r.out).count() == 3);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Whatever colour a player picks, with teams everybody is in their team's:
/// from the beginning, and picked in the middle of a match (the owner).
#[test]
fn with_teams_everybody_is_in_the_colour_of_their_team() {
    let _one = one_package();
    let dir = folder("multiplayer-team-colours");
    let (orange, avocado) = ("#be4812", "#a4ac48");
    for (n, (map, mode)) in [
        ("courtyard", "teams"),
        ("crossfire", "flags"),
        ("CTF_Fortress", "flying_flags"),
    ]
    .into_iter()
    .enumerate()
    {
        let picked = "7 7 7 7 7 7 7 7 7 7 7 7 7 7 7 7 7 7 7 7 7 7 7 7";
        let rules = [("menu", "no"), ("bots", "5"), ("mode", mode), ("colours", picked)];
        let mut a = package(&dir.join(n.to_string()), map, &rules);
        run(&mut a, 10);
        let all_right = |a: &mut App| {
            let all = rows(a);
            let team = |r: &Row| [orange, avocado][r.team];
            let me = all.iter().find(|r| !r.bot).unwrap();
            assert!(character(a, "character").ends_with(team(me)), "{mode}");
            let bots: Vec<&Row> = all.iter().filter(|r| r.bot && !r.out).collect();
            assert_eq!(bots.len(), 5, "{mode}");
            for bot in bots {
                let (h, w) = (named(a, &bot.name), &a.ed.world.things);
                let ObjectRef::Thing(h) = h else { panic!() };
                let tint = w.props[w.row(h).unwrap()].get("tint").unwrap().to_string();
                let c = u32::from_str_radix(&team(bot)[1..], 16).unwrap();
                let c = format!("{}{}{}", c >> 16, c >> 8 & 255, c & 255);
                let digits: String = tint.chars().filter(char::is_ascii_digit).collect();
                assert_eq!(digits, c, "{mode}: {}", bot.name);
            }
        };
        all_right(&mut a);
        // There is no colour to pick, nor does it matter if one is.
        command(&mut a, "fire Menu GuiOn");
        run(&mut a, 3);
        press(&mut a, "MatchSettings");
        press(&mut a, "TabSettingsCharacter");
        assert_eq!(on_screen(&mut a, "Menu", "Whose").as_deref(), Some("Choose your fighter"));
        assert_eq!(on_screen(&mut a, "Menu", "Colour3"), None);
        press(&mut a, "Look2");
        command(&mut a, "fire Menu PressElement Colour3");
        run(&mut a, 5);
        all_right(&mut a);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// The cog's page changes the player's own settings, by the player's own
/// press; the game, and the console, press its buttons in vain.
#[test]
fn the_settings_page_is_the_player_s_alone() {
    let _one = one_package();
    let dir = folder("multiplayer-settings");
    let mut a = package(&dir, "courtyard", &[]);
    run(&mut a, 10);
    a.take_options();
    press(&mut a, "Settings");
    let shown = |a: &mut App| {
        a.take_options();
        run(a, 2);
        // (On two of its tabs.)
        ["Quality", "Music", "Sound", "Shadows", "Fullscreen"].map(|e| {
            let tab = if ["Music", "Sound"].contains(&e) { "Sound" } else { "Settings" };
            command(a, &format!("fire Menu SetGuiPage {tab}"));
            run(a, 2);
            on_screen(a, "Menu", e).unwrap()
        })
    };
    a.choose_quality(Some(fio_app::quality::Quality::Low));
    assert_eq!(shown(&mut a), ["Low", "100 %", "100 %", "On", "On"]);
    press(&mut a, "QualityMore");
    press(&mut a, "ShadowsMore");
    press(&mut a, "TabSettingsSound");
    press_at(&mut a, "MusicSlider", 0.88);
    press_at(&mut a, "SoundSlider", 0.0);
    assert!(!a.ui.settings.prefs.female_announcer);
    press(&mut a, "AnnouncerMore");
    a.take_options();
    run(&mut a, 2);
    assert_eq!(on_screen(&mut a, "Menu", "Announcer").as_deref(), Some("Female"));
    assert!(a.ui.settings.prefs.female_announcer);
    assert_eq!(shown(&mut a), ["Medium", "90 %", "0 %", "Off", "On"]);
    assert_eq!(a.ui.settings.audio_volume("music_volume"), 90);
    assert!(!a.ui.settings.dynamic_shadows());
    for press in ["MusicSlider", "MusicSlider,10", "QualityMore"] {
        command(&mut a, &format!("fire Menu PressElement {press}"));
    }
    run(&mut a, 5);
    assert_eq!(shown(&mut a), ["Medium", "90 %", "0 %", "Off", "On"]);
    press(&mut a, "TabSettingsSound");
    assert_eq!(along(&mut a, "MusicSlider"), Some(0.9));
    press(&mut a, "SoundBack");
    assert_eq!(on_screen(&mut a, "Menu", "Host").as_deref(), Some("START"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// DM_Retro's lift takes its Speaker along, and its music and the song
/// are never both to be heard: mixed as in a match, with an ear carried about.
#[test]
fn a_lift_takes_its_music_along() {
    let _one = one_package();
    let dir = folder("multiplayer-lifts");
    let mut a = package(&dir, "DM_Retro", &[("menu", "no"), ("bots", "0")]);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let (mut view, mut mixer) = fio_audio::AudioView::offline(&root, 48_000);
    // (The lift's music is in the 1970s pack, as `GameAudio::new` has it.)
    let mut packs = fio_sim::assets::Assets::new(&root);
    view.library.set_user_packs(Box::new(move |rel| packs.bytes(rel)));
    a.audio.view = view;
    let at = |a: &App, name: &str| {
        let ObjectRef::Thing(h) = named(a, name) else {
            panic!("{name}")
        };
        let t = &a.ed.world.things;
        t.pos[t.row(h).unwrap()]
    };
    let tell = |a: &mut App, name: &str, input: &str, with: &str| {
        let o = named(a, name);
        let id = a.uuid_of(o);
        let s = a.session.as_mut().unwrap();
        s.fire_input_to(&mut a.ed.world, name, &id, input, with);
    };
    let doors = |a: &mut App, input: &str| {
        for door in ["L", "R", "L2", "R2"] {
            tell(a, &format!("Elevator_Door_1_{door}"), input, "");
        }
    };
    // So many ticks with the ear there: how loud the last of them was.
    let song = "assets/music/Track 05.ogg";
    let mut hear = |a: &mut App, ticks: usize, ear: [f64; 3]| {
        let mut out = vec![0.0f32; 2 * 48_000 / 60];
        let mut loud = 0.0f32;
        for n in 0..ticks {
            run(a, 1);
            a.session.as_mut().unwrap().music = Some((song.to_string(), 0.5));
            let ear = fio_app::sound::listener(ear.map(|v| v as f32), [0.0, 0.0, -1.0]);
            a.audio.frame(a.session.as_mut(), &a.ed.world, &[ear]);
            mixer.render(&mut out);
            if n + 20 >= ticks {
                loud = out.iter().fold(loud, |l, s| l.max(s.abs()));
            }
        }
        loud
    };
    let (far, lobby) = ([-16.0, 100.0, -1400.0], [-16.0, 100.0, -240.0]);
    let cab = [-16.0, 90.0, -80.0];
    // The song, once it is loaded. Beside the lift's closed doors it goes on.
    let begun = std::time::Instant::now();
    while a.audio.music().is_none() {
        assert!(begun.elapsed().as_secs() < 60, "the song does not load");
        hear(&mut a, 1, far);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    hear(&mut a, SECOND, lobby);
    assert_eq!(a.audio.music(), Some(song));
    // They open before one: the song comes to its end, the lift is heard.
    doors(&mut a, "Open");
    hear(&mut a, 2 * SECOND, lobby);
    assert_eq!(a.audio.music(), None, "the doors are open");
    // (The song's end is a few seconds long.)
    hear(&mut a, 12 * SECOND, cab);
    assert_eq!(a.audio.music(), None);
    assert_eq!(a.audio.view.playing(), 1, "the lift's music");
    // In and out as fast as one likes begins no song.
    for _ in 0..20 {
        hear(&mut a, SECOND, far);
        assert_eq!(a.audio.music(), None);
        hear(&mut a, 2, cab);
    }
    // Away for longer it does, and in the lift that goes it is gone at once.
    hear(&mut a, 2 * SECOND, far);
    assert_eq!(a.audio.music(), Some(song));
    {
        let (lift, speaker) = ("Elevator", "Elevator_Music");
        let from = at(&a, speaker);
        tell(&mut a, lift, "SetPathTarget", "Elevator_F2");
        tell(&mut a, lift, "MoveToPathNode", "");
        let mut most = 0.0f32;
        for tick in 0..12 * SECOND {
            let s = at(&a, speaker);
            let loud = hear(&mut a, 1, [s.x, s.y - 60.0, s.z]);
            assert_eq!(a.audio.music(), None, "{lift} {tick}");
            // (After a second and a half it arrives: its doors.)
            if (SECOND..SECOND + 20).contains(&tick) {
                assert_eq!(a.audio.view.playing(), 1, "{lift} {tick}: only the lift's");
            }
            // (Between its notes the radio is all but silent for a third of a
            // second.)
            if (SECOND / 2..SECOND + 20).contains(&tick) {
                most = most.max(loud);
            }
        }
        // (Its speaker is a soft one, 0.35, and the radio's softest second a
        // tenth of full: nothing at all is what this must not be.)
        assert!(most > 0.008, "{lift}: its music is {most} loud");
        let gone = at(&a, speaker) - from;
        assert!(
            gone.y > 200.0 && gone.x == 0.0 && gone.z == 0.0,
            "{lift}: {gone:?}"
        );
        assert!(hear(&mut a, SECOND, [cab[0], -9000.0, cab[2]]) < 0.01, "far off: nothing");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// The announcer says when a minute is left, once, and not as a match of just
/// a minute begins.
#[test]
fn the_announcer_says_how_long_there_is() {
    let _one = one_package();
    let dir = folder("multiplayer-minutes");
    for (seconds, said_so) in [("62", 1), ("60", 0)] {
        let rules = [
            ("menu", "no"),
            ("bots", "0"),
            ("countdown", "0"),
            ("time_limit", seconds),
        ];
        let mut a = package(&dir, "courtyard", &rules);
        let heard = |a: &App| said(a, "Played assets/sounds/multiplayer/male_1min_remaining.mp3");
        run(&mut a, SECOND);
        assert_eq!(heard(&a), 0);
        run(&mut a, 6 * SECOND);
        assert_eq!(heard(&a), said_so, "{seconds} seconds");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Before a match the announcer counts, in the voice the player has chosen,
/// and nobody moves; a klaxon and the music begin it, a buzzer ends it.
#[test]
fn the_announcer_counts_and_the_music_begins() {
    let _one = one_package();
    let dir = folder("multiplayer-announcer");
    let rules = [
        ("menu", "no"),
        ("bots", "2"),
        ("mode", "teams"),
        ("time_limit", "4"),
        ("countdown", "4"),
        ("mixed", "no"),
    ];
    let mut a = package(&dir, "courtyard", &rules);
    let heard = |a: &App, file: &str| said(a, &format!("Played assets/sounds/multiplayer/{file}"));
    run(&mut a, 40);
    assert_eq!(heard(&a, "male_321.mp3"), 0, "the last three seconds");
    run(&mut a, 10);
    assert_eq!(heard(&a, "male_321.mp3"), 1);
    assert_eq!(heard(&a, "flag_taken.mp3"), 0);
    let status = |a: &mut App| on_screen(a, "Status", "status").unwrap();
    assert_eq!(status(&mut a), "The match begins in 3");
    // Forward is held, and nobody goes anywhere; the clock waits.
    let places = |a: &mut App| rows(a).iter().map(|r| r.at).collect::<Vec<_>>();
    key(&mut a, KeyCode::KeyW, true);
    let before = places(&mut a);
    run(&mut a, 2 * SECOND);
    assert_eq!(places(&mut a), before);
    assert_eq!(status(&mut a), "The match begins in 2");
    assert_eq!(on_screen(&mut a, "Clock", "clock").as_deref(), Some("0:04"));
    let music = |a: &App| a.session.as_ref().unwrap().music.clone();
    assert_eq!(music(&a), None, "not before the match");
    run(&mut a, 2 * SECOND);
    assert_eq!(heard(&a, "flag_taken.mp3"), 1);
    let (track, loud) = music(&a).unwrap();
    assert!(track.starts_with("assets/music/Track 0") && loud <= 0.5);
    run(&mut a, SECOND);
    assert_ne!(places(&mut a), before);
    key(&mut a, KeyCode::KeyW, false);
    assert_eq!(heard(&a, "buzzer.ogg"), 0);
    run(&mut a, 3 * SECOND + 10);
    assert_eq!(heard(&a, "buzzer.ogg"), 1);
    assert_eq!(heard(&a, "male_321.mp3"), 2, "and before its end");
    assert_eq!(music(&a), None);
    a.ui.settings.prefs.female_announcer = true;
    a.take_options();
    command(&mut a, "sound \"assets/sounds/multiplayer/{options.announcer}_321.mp3\"");
    assert_eq!(heard(&a, "female_321.mp3"), 1);
    for team in ["green", "orange"] {
        let word = format!("assets/sounds/multiplayer/{{options.announcer}}_{team}_wins.mp3");
        command(&mut a, &format!("sound \"{word}\""));
        assert_eq!(heard(&a, &format!("female_{team}_wins.mp3")), 1);
    }
    // (She has no word for it yet, and nobody is told that a file is missing.)
    command(&mut a, "sound \"assets/sounds/multiplayer/{options.announcer}_orange_captured.mp3\"");
    assert_eq!(heard(&a, "female_orange_captured.mp3"), 0);
    std::fs::remove_dir_all(dir).unwrap();
}

/// The game may ask for the network: whoever plays it is asked first, and
/// until they allow it no port is open.
#[test]
fn the_network_is_the_player_s_to_allow() {
    let _one = one_package();
    let dir = folder("multiplayer-network");
    let mut a = package(&dir, "courtyard", &[]);
    run(&mut a, 10);
    a.take_options();
    let on = |a: &mut App, button: &str| {
        press(a, button);
        a.take_options();
        run(a, 2);
    };
    on(&mut a, "Host");
    assert_eq!(set_to(&mut a, "GAME").as_deref(), Some("SINGLE PLAYER"));
    // One who plays alone is asked nothing.
    on(&mut a, "Next");
    assert_eq!(a.net.asks, None);
    on(&mut a, "CharacterBack");
    turn(&mut a, "GAME", "Less");
    assert_eq!(set_to(&mut a, "GAME").as_deref(), Some("INTERNET"));
    assert_eq!(on_screen(&mut a, "Menu", "Watch"), None);
    for (button, wish) in [("Networking", Wish::Window), ("NextInternet", Wish::Host)] {
        on(&mut a, button);
        assert_eq!(a.net.asks, Some(wish));
        assert!(a.typing_over_play());
        a.answer_network(None);
        assert!(!a.net.open && a.net.net.is_none() && a.want_grab);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

fn character(a: &App, key: &str) -> String {
    let t = &a.ed.world.things;
    let first = |r: &usize| {
        t.props[*r]
            .get("primary")
            .is_some_and(|v| *v == fio_json::Value::Bool(true))
    };
    let r = (0..t.len()).find(first).unwrap();
    t.props[r]
        .get(key)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .into()
}

/// The tiles of the character page, by name, with whom each shows; a star on
/// the chosen one.
fn tiles(a: &mut App) -> Vec<String> {
    let carrier = named(a, "Menu");
    let s = a.session.as_mut().unwrap();
    let guis = s.screen_guis(&a.ed.world, 0);
    let g = guis.iter().find(|g| g.carrier == carrier).unwrap();
    let all = g.layout.get("elements").and_then(|e| e.as_array()).unwrap();
    let of = |(e, v): (&fio_json::Value, &fio_sim::gui::ElementView)| {
        let e = e.as_object().unwrap();
        let who = fio_sim::gui::character_of(e).filter(|_| v.shown)?;
        let star = if fio_sim::gui::flag(e, fio_sim::gui::CHOSEN, false) {
            "*"
        } else {
            ""
        };
        Some(format!("{star}{}: {who}", v.text))
    };
    all.iter().zip(g.views.iter()).filter_map(of).collect()
}

/// Each player chooses who to be: with teams the Marine in the team's colour
/// or the team's flyer, else whoever they like.
#[test]
fn a_character_is_chosen_for_each_player() {
    let _one = one_package();
    let dir = folder("multiplayer-who");
    let mut a = package(&dir, "courtyard", &[]);
    run(&mut a, 10);
    press(&mut a, "Host");
    press(&mut a, "Next");
    let shown = |who: &str| {
        let all = [
            "Marine: Marine, Helmet",
            "Brute: Brute",
            "Hazmat: Hazmat",
            "Flyer: Flyer",
            "Angel: Angel",
        ];
        let name = |t: &&str| who.starts_with(&t[..t.find(':').unwrap()]);
        let all = all.map(|t| {
            if name(&t) {
                format!("*{who}")
            } else {
                t.into()
            }
        });
        all.to_vec()
    };
    assert_eq!(tiles(&mut a), shown("Marine: Marine, Helmet"));
    press(&mut a, "Look4");
    assert_eq!(tiles(&mut a), shown("Flyer: Flyer"));
    // The flyer, the hazmat man and the marine have a colour to pick; each
    // keeps his own.
    press(&mut a, "Colour8");
    let purple = "Flyer: Flyer, #8020c0";
    assert_eq!(tiles(&mut a), shown(purple));
    press(&mut a, "Look3");
    press(&mut a, "Colour7");
    let blue = tiles(&mut a);
    assert_eq!(
        blue[2..],
        ["*Hazmat: Hazmat, #3c73e1", purple, "Angel: Angel"]
    );
    press(&mut a, "Colour4");
    assert_eq!(tiles(&mut a)[2], "*Hazmat: Hazmat", "his own orange");
    press(&mut a, "Look4");
    press(&mut a, "Colour1");
    press(&mut a, "Look5");
    press(&mut a, "Colour3");
    assert_eq!(tiles(&mut a)[4], "*Angel: Angel, #d73c32");
    press(&mut a, "Colour2");
    press(&mut a, "Look1");
    assert_eq!(tiles(&mut a), shown("Marine: Marine, Helmet"));
    press(&mut a, "CharacterBack");
    turn(&mut a, "MODE", "More");
    turn(&mut a, "BOTS", "Less");
    turn(&mut a, "YOUR TEAM", "More");
    turn(&mut a, "GAME", "More");
    turn(&mut a, "PLAYERS HERE", "More");
    press(&mut a, "NextLocal");
    // All four, the hazmat suit in the team's colour as well.
    let shown = |at: usize| {
        let mut all = [
            "Marine: Marine, Helmet, #a4ac48",
            "Flyer: Flyer, #a4ac48",
            "Hazmat: Hazmat, #a4ac48",
            "Angel: Angel, #a4ac48",
        ]
        .map(String::from);
        all[at].insert(0, '*');
        all.to_vec()
    };
    assert_eq!(tiles(&mut a), shown(0));
    assert_eq!(on_screen(&mut a, "Menu", "ColourLabel"), None);
    for (tile, at) in [("Look3", 2), ("Look2", 1)] {
        press(&mut a, tile);
        assert_eq!(tiles(&mut a), shown(at));
    }
    press(&mut a, "Other");
    assert_eq!(
        tiles(&mut a),
        shown(0),
        "the other player has chosen nothing yet"
    );
    press(&mut a, "Look3");
    press(&mut a, "Play");
    run(&mut a, 20);
    let who = |a: &App| ["character", "character_2"].map(|k| character(a, k));
    assert_eq!(who(&a), ["Flyer, #a4ac48", "Hazmat, #a4ac48"]);
    let s = a.session.as_ref().unwrap();
    assert_eq!([0, 1].map(|p| s.players[p].body.flies), [true, false]);
    // M shows the match again; with other teams they are others.
    tap(&mut a, KeyCode::KeyM);
    turn(&mut a, "YOUR TEAM", "More");
    press(&mut a, "Next");
    assert_eq!(tiles(&mut a)[1], "*Flyer: Flyer, #be4812");
    press(&mut a, "Play");
    run(&mut a, 20);
    assert_eq!(who(&a), ["Flyer, #be4812", "Hazmat, #be4812"]);
    // Where everybody flies there is one: charcoal, with teams in theirs.
    tap(&mut a, KeyCode::KeyM);
    turn(&mut a, "MODE", "More");
    turn(&mut a, "MODE", "More");
    assert_eq!(set_to(&mut a, "MODE").as_deref(), Some("FLYING DEATHMATCH"));
    press(&mut a, "Next");
    assert_eq!(tiles(&mut a), ["*Flyer: Flyer", "Angel: Angel"]);
    press(&mut a, "CharacterBack");
    turn(&mut a, "MODE", "More");
    press(&mut a, "Next");
    assert_eq!(
        tiles(&mut a),
        ["*Flyer: Flyer, #be4812", "Angel: Angel, #be4812"]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Another arena is another map: what was chosen goes along.
#[test]
fn another_arena_goes_on_with_what_was_chosen() {
    let _one = one_package();
    let dir = folder("multiplayer-on");
    let mut a = package(&dir, "courtyard", &[]);
    run(&mut a, 10);
    press(&mut a, "Host");
    turn(&mut a, "BOT SKILL", "More");
    // An arena made for flags is as good for a deathmatch: the mode stays.
    choose_arena(&mut a, "CTF TUNNEL");
    assert_eq!(set_to(&mut a, "MODE").as_deref(), Some("DEATHMATCH"));
    choose_arena(&mut a, "CTF HEXAGON");
    turn(&mut a, "MODE", "More");
    turn(&mut a, "MODE", "More");
    let shown: Vec<_> = ["ARENA", "MODE", "BOTS"]
        .map(|r| set_to(&mut a, r).unwrap())
        .into();
    assert_eq!(shown, ["CTF HEXAGON", "CAPTURE THE FLAG", "10"]);
    turn(&mut a, "BOTS", "Less");
    press(&mut a, "Next");
    press(&mut a, "Play");
    a.poll_saves(true);
    run(&mut a, 30);
    assert!(a.playing(), "{}", a.ui.status);
    assert_eq!(arena(&a), "CTF_Hexagon");
    assert_eq!(set_to(&mut a, "MODE"), None);
    assert_eq!(
        on_screen(&mut a, "Clock", "leader").as_deref(),
        Some("First to 10")
    );
    assert_eq!(rows(&mut a).iter().filter(|r| r.bot && !r.out).count(), 9);
    assert!(
        state(&mut a).contains("now\tskill hard"),
        "{}",
        state(&mut a)
    );
    // R stays there, and the way back is as good.
    tap(&mut a, KeyCode::KeyR);
    assert_eq!(arena(&a), "CTF_Hexagon");
    tap(&mut a, KeyCode::KeyM);
    // (With flags there are only the arenas called CTF.)
    assert_eq!(arenas(&mut a), ["CTF TUNNEL", "CTF HEXAGON"]);
    choose_arena(&mut a, "CTF TUNNEL");
    press(&mut a, "Next");
    press(&mut a, "Play");
    a.poll_saves(true);
    run(&mut a, 30);
    assert_eq!(
        (
            &*arena(&a),
            rows(&mut a).iter().filter(|r| r.bot && !r.out).count()
        ),
        ("CTF_Tunnel", 7)
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// A player takes the flag, drops it, takes it again and brings it home; and
/// three times is enough.
#[test]
fn flags_are_taken_dropped_brought_back_and_captured() {
    const RED: [f64; 3] = [-900.0, 50.0, 0.0];
    const BLUE: [f64; 3] = [900.0, 50.0, 0.0];
    let _one = one_package();
    let dir = folder("multiplayer-flags");
    let mut rules = alone("flags");
    rules.extend([
        ("respawn", "1"),
        ("flag_return", "5"),
        ("intermission", "1"),
        ("capture_limit", "3"),
    ]);
    let mut a = package(&dir, "crossfire", &rules);
    run(&mut a, 5);
    let blue = |a: &App| thing(a, "Blue flag");
    assert_eq!(blue(&a), ([900.0, 50.0, 0.0], true));
    go(&mut a, "!player", BLUE);
    assert!(!blue(&a).1, "it is carried");
    // Whoever carries it wears it, and keeps their own colours.
    let worn = |a: &App| a.session.as_ref().unwrap().players[0].above.clone();
    assert!(
        worn(&a).ends_with("| assets/sprites/multiplayer/blue_flag.png"),
        "{}",
        worn(&a)
    );
    assert_eq!(character(&a, "character"), "Marine, Helmet, #be4812");
    assert_eq!(
        on_screen(&mut a, "Status", "status").as_deref(),
        Some("You have the Avocado flag: take it to yours")
    );
    let flags = |a: &mut App| ["State1", "State2"].map(|e| on_screen(a, "Clock", e).unwrap());
    assert_eq!(flags(&mut a), ["HOME", "YOU"]);

    // Whoever dies drops it where they are, and it goes home by itself.
    go(&mut a, "!player", [0.0, 50.0, 800.0]);
    run(&mut a, 2 * SECOND);
    command(&mut a, "hurt !player 1000");
    run(&mut a, 6);
    let (at, seen) = blue(&a);
    assert!(
        seen && at[0].abs() < 40.0 && (at[2] - 800.0).abs() < 40.0 && (at[1] - 50.0).abs() < 4.0,
        "{at:?}"
    );
    assert_eq!(worn(&a), "");
    assert_eq!(row(&mut a, "You").frags, -1);
    run(&mut a, 4 * SECOND);
    assert_eq!(blue(&a).0[2], at[2], "not yet");
    run(&mut a, 2 * SECOND);
    assert_eq!(blue(&a), ([900.0, 50.0, 0.0], true));

    // (A click brings the player back.)
    a.shot = true;
    frames(&mut a, 30);
    for captures in 1..=3 {
        go(&mut a, "!player", BLUE);
        go(&mut a, "!player", RED);
        assert_eq!(row(&mut a, "You").captures, captures);
        // It is announced, one after another.
        let (line, _) = a.play_hud.messages.shown(1);
        assert_eq!(line, "Orange team captured the flag!");
        // (Both sounds are there to be played.)
        assert_eq!(said(&a, "is not a sound in"), 0);
        if captures == 1 {
            run(&mut a, 6 * SECOND);
            let voice = "Played assets/sounds/multiplayer/male_";
            assert_eq!(said(&a, &format!("{voice}orange_scores.mp3")), 1);
            assert_eq!(said(&a, &format!("{voice}green_captured.mp3")), 0);
        }
    }
    assert_eq!(
        on_screen(&mut a, "Board", "title").as_deref(),
        Some("Orange wins with 3")
    );
    run(&mut a, SECOND + 5);
    assert_eq!(row(&mut a, "You").captures, 0, "the next match");
    assert_eq!(on_screen(&mut a, "Board", "title"), None);
    std::fs::remove_dir_all(dir).unwrap();
}

/// In every arena the bots play what is played there, by themselves.
#[test]
fn bots_play_every_arena_as_it_is_meant() {
    let _one = one_package();
    let dir = folder("multiplayer-bots");
    for (map, bots, frags, captures) in [
        ("courtyard", "4", 10, 0),
        ("crossfire", "6", 10, 1),
        ("CTF_Fortress", "8", 8, 1),
    ] {
        let mode = match map {
            "crossfire" => "flags",
            "CTF_Fortress" => "flying_flags",
            _ => "free",
        };
        let mut a = package(
            &dir,
            map,
            &[
                ("menu", "no"),
                ("mode", mode),
                ("bots", bots),
                ("time_limit", "0"),
                ("frag_limit", "0"),
                ("capture_limit", "0"),
            ],
        );
        // (Crossfire has a capture a minute, Fortress two or three an hour.)
        let mut minutes = 0;
        loop {
            run(&mut a, 60 * SECOND);
            minutes += 1;
            let rows = rows(&mut a);
            let deaths = rows.iter().map(|r| r.deaths).sum::<i32>();
            let brought = rows.iter().map(|r| r.captures).sum::<i32>();
            if deaths >= frags && brought >= captures {
                break;
            }
            assert!(deaths >= 2 * minutes, "{map}: {rows:?}");
            assert!(minutes < 40, "{map}: {rows:?}");
        }
        assert!(said(&a, ".OnPickup ") > 0, "{map}: nobody took anything");
        assert!(
            a.session.as_ref().unwrap().game.as_ref().unwrap().running(),
            "{}",
            a.ui.status
        );
        assert_eq!(said(&a, "no way"), 0);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Twelve bots, the most there can be, begin in every arena, each at a place of
/// their own, on their feet and in the match.
#[test]
fn twelve_bots_begin_beside_each_other() {
    let _one = one_package();
    let dir = folder("multiplayer-twelve");
    for (map, mode) in [
        ("crossfire", "flags"),
        ("CTF_Hexagon", "flags"),
        ("CTF_Tunnel", "flags"),
        ("CTF_Fortress", "flying_flags"),
        ("DM_Retro", "free"),
        ("DM_Fan", "free"),
    ] {
        let rules = [("menu", "no"), ("mode", mode), ("bots", "12")];
        let mut a = package(&dir, map, &rules);
        // (At once: before long one walks past another.)
        run(&mut a, 3);
        let all = rows(&mut a);
        assert_eq!(all.iter().filter(|r| r.bot && !r.out).count(), 12, "{map}");
        for (i, r) in all.iter().enumerate() {
            for o in &all[..i] {
                let d: f64 = (0..3).map(|k| (r.at[k] - o.at[k]).powi(2)).sum();
                assert!(d.sqrt() > 60.0, "{map}: {} in {}, {:?}", r.name, o.name, r.at);
            }
        }
        // (The match begins, they go off, and nobody has fallen out of it.)
        run(&mut a, 12 * SECOND);
        let later = rows(&mut a);
        let gone = |n: usize| (0..3).any(|k| (later[n].at[k] - all[n].at[k]).abs() > 100.0);
        let went = (0..all.len()).filter(|&n| all[n].bot && gone(n)).count();
        assert!(went >= 10, "{map}: {went} went off");
    }
}

/// The same from the menu, as a player does it: the game's code has far less
/// to spend on a button than while a map loads, and it must go on running.
#[test]
fn twelve_bots_are_begun_with_by_a_button() {
    let _one = one_package();
    let dir = folder("multiplayer-button");
    for (map, mode) in [
        ("CTF_Hexagon", "flags"),
        ("CTF_Fortress", "flying_flags"),
        ("crossfire", "flags"),
        ("DM_Retro", "free"),
        ("DM_Fan", "free"),
        ("CTF_Tunnel", "flags"),
    ] {
        let mut a = package(&dir, map, &[("mode", mode), ("bots", "12"), ("countdown", "0")]);
        run(&mut a, 5);
        for button in ["Host", "Next", "Play"] {
            press(&mut a, button);
        }
        run(&mut a, 30);
        let running = |a: &App| a.session.as_ref().unwrap().game.as_ref().is_some_and(|g| g.running());
        assert!(running(&a), "{map}: the game's code stopped");
        let bots = |a: &mut App| rows(a).iter().filter(|r| r.bot && !r.out).count();
        assert_eq!(bots(&mut a), 12, "{map}");
        run(&mut a, 6 * SECOND);
        assert!(running(&a), "{map}: the game's code stopped later");
    }
}

/// Every arena is gone to from the menu of another, with as many bots as its
/// slider has: the game's code gets through the load of the biggest of them.
#[test]
fn every_arena_is_gone_to_from_the_menu() {
    let _one = one_package();
    let dir = folder("multiplayer-goes-on");
    for name in ["CTF HEXAGON", "CTF TUNNEL", "CTF FORTRESS", "DM RETRO", "DM FAN"] {
        let mut a = package(&dir, "courtyard", &[]);
        run(&mut a, 5);
        press(&mut a, "Host");
        if name == "CTF FORTRESS" {
            // (Which is for those who fly: the last of the modes.)
            turn(&mut a, "MODE", "Less");
        }
        // (Each arena brings its own number of bots.)
        choose_arena(&mut a, name);
        press_at(&mut a, "Bots", 0.99);
        assert_eq!(set_to(&mut a, "BOTS").as_deref(), Some("12"), "{name}");
        press(&mut a, "Next");
        press(&mut a, "Play");
        a.poll_saves(true);
        run(&mut a, 2 * SECOND);
        assert_eq!(arena(&a).to_uppercase().replace('_', " "), name);
        let game = a.session.as_ref().unwrap().game.as_ref();
        assert!(game.is_some_and(|g| g.running()), "{name}: the game's code stopped");
        let bots = rows(&mut a).iter().filter(|r| r.bot && !r.out).count();
        assert_eq!(bots, 12, "{name}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// In the flying modes everybody is a flyer with its mouth and what it finds,
/// stays below the ceiling and goes by the arena's air; and on foot again
/// they are as they were.
#[test]
fn everybody_flies_in_the_flying_modes() {
    let _one = one_package();
    let dir = folder("multiplayer-flying");
    // (With `mixed` asked for as well: in a flying mode nobody is on foot.)
    for (map, mode, seconds, mixed, floor, ceiling) in [
        ("courtyard", "flying", 60, "no", 0.0, 384.0),
        ("crossfire", "flying_flags", 90, "no", 0.0, 384.0),
        ("CTF_Fortress", "flying_flags", 90, "yes", -1150.0, 1150.0),
        ("CTF_Fortress", "flying", 90, "no", -1150.0, 1150.0),
    ] {
        let rules = [
            ("menu", "no"),
            ("mode", mode),
            ("bots", "8"),
            ("time_limit", "0"),
            ("mixed", mixed),
        ];
        let mut a = package(&dir, map, &rules);
        run(&mut a, SECOND);
        let s = a.session.as_ref().unwrap();
        assert!(s.players[0].body.flies);
        let look = character(&a, "character");
        assert!(look.starts_with("Flyer") || look.starts_with("Angel"), "{look}");
        let s = a.session.as_ref().unwrap();
        // With nothing but the mouth there is a crosshair to aim it by.
        assert_eq!(s.players[0].arms.active, None);
        let mut hud = crate::hud::PlayHud::default();
        hud.read(&a.ed.world, s);
        assert!(hud.aims() && hud.counts() == ["\u{221e}"]);
        let bots: Vec<String> = rows(&mut a)
            .iter()
            .filter(|r| r.bot && !r.out)
            .map(|r| r.name.clone())
            .collect();
        for bot in &bots {
            let has = inventory(&a, bot);
            assert!(!has.contains_key("gun1"), "{bot}: {has:?}");
            let kind = property(&a, bot, "monster_type").unwrap();
            assert_eq!(kind.as_str(), Some("flying"), "{map}: {bot}");
        }
        // In the colour of their team, or each in a colour of its own.
        let mut tints: Vec<String> = bots
            .iter()
            .map(|b| format!("{:?}", property(&a, b, "tint").unwrap()))
            .collect();
        tints.sort();
        tints.dedup();
        assert_eq!(
            tints.len(),
            if mode == "flying" { 8 } else { 2 },
            "{tints:?}"
        );
        let mut highest = 0.0f64;
        // (The console keeps only its last lines.)
        let mut taken = false;
        for _ in 0..seconds {
            run(&mut a, SECOND);
            taken |= said(&a, ".OnPickup ") > 0;
            for r in rows(&mut a).iter().filter(|r| r.bot && !r.out) {
                assert!(r.at[1] > floor && r.at[1] < ceiling, "{map}: {r:?}");
                highest = highest.max(r.at[1]);
            }
        }
        // (Without flags nobody has to leave the nests' height, which is -72.)
        let from = if (map, mode) == ("CTF_Fortress", "flying") { -72.0 } else { 0.0 };
        assert!(highest - from > 200.0, "{map}: they keep to the floor: {highest}");
        let rows = rows(&mut a);
        assert!(rows.iter().map(|r| r.deaths).sum::<i32>() >= 4, "{rows:?}");
        assert!(taken, "{map}: nobody took anything");
        // A player flies no farther up than the ceiling either.
        go(&mut a, "!player", [0.0, 250.0, 700.0]);
        key(&mut a, KeyCode::Space, true);
        run(&mut a, 3 * SECOND);
        key(&mut a, KeyCode::Space, false);
        let top = f64::from(a.session.as_ref().unwrap().players[0].body.pos.y);
        assert!(top < ceiling, "{map}: {top}");
        if map == "courtyard" {
            tap(&mut a, KeyCode::KeyM);
            for _ in 0..2 {
                turn(&mut a, "MODE", "More");
            }
            assert_eq!(set_to(&mut a, "MODE").as_deref(), Some("DEATHMATCH"));
            press(&mut a, "Next");
            press(&mut a, "Play");
            run(&mut a, SECOND);
            for bot in &bots {
                let has = inventory(&a, bot);
                assert!(has.contains_key("gun1"), "{bot}: {has:?}");
                let kind = property(&a, bot, "monster_type").unwrap();
                assert_eq!(kind.as_str(), Some("human"));
            }
            assert!(!a.session.as_ref().unwrap().players[0].body.flies);
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// A bot that a wire gave the shotgun has it, and does not wait where the
/// arena's is for one it cannot take: it goes for Haste, which it knows of.
#[test]
fn a_bot_given_a_weapon_knows_it_has_it() {
    let _one = one_package();
    let dir = folder("multiplayer-given");
    let (mut a, name) = one_bot(&dir);
    go(&mut a, "!player", [-1000.0, 50.0, -1000.0]);
    command(&mut a, "notarget on");
    command(&mut a, &format!("give {name} gun2"));
    command(&mut a, &format!("fire {name} GiveItem knows Haste 5"));
    go(&mut a, &name, [370.0, 96.0, 0.0]);
    let has = |a: &App| {
        property(a, &name, "above").is_some_and(|v| v.as_str().is_some_and(|s| !s.is_empty()))
    };
    let mut waited = 0;
    while !has(&a) && waited < 20 {
        run(&mut a, SECOND);
        waited += 1;
    }
    assert!(waited < 20, "{}", state(&mut a));
    drop(a);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Every arena that is shipped has one Haste, neither none nor two (owner).
#[test]
fn every_arena_has_one_haste() {
    let of = example("multiplayer");
    let list = std::fs::read_to_string(of.join("game/data/arenas.txt")).unwrap();
    let arenas: std::collections::BTreeSet<&str> = list
        .lines()
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    assert!(arenas.len() >= 3);
    for arena in arenas {
        // (Some are not the package's, but in Fio's folder of maps.)
        let maps = [of.clone(), fio_sim::assets::default_project_root()];
        let mut maps = maps.iter().map(|at| at.join(format!("maps/{arena}.json")));
        let map = std::fs::read_to_string(maps.find(|m| m.is_file()).unwrap()).unwrap();
        let map = fio_json::parse(&map).unwrap();
        let things = map.get("things").unwrap().as_array().unwrap();
        let name = |t: &&Value| {
            let name = t
                .get("properties")
                .and_then(|p| p.get("name"))
                .and_then(Value::as_str);
            t.get("type").and_then(Value::as_str) == Some("prop_physics")
                && name.is_some_and(|n| n.starts_with("Haste"))
        };
        // (DM Fan has Rage in its place.)
        let most = usize::from(arena != "DM_Fan");
        assert_eq!(things.iter().filter(name).count(), most, "{arena}");
    }
}

/// What an arena has for one kind of match only: two relays, "Flags on" and
/// "Flags off", with whatever the map wires to them. Here a wall that is there
/// with flags, a group of the editor, and the way through it.
#[test]
fn a_fence_stands_only_while_there_are_flags() {
    let _one = one_package();
    for (mode, stands) in [
        ("free", false),
        ("teams", false),
        ("flags", true),
        ("flying_flags", true),
        ("flying", false),
    ] {
        let dir = folder("multiplayer-fence");
        let project = dir.join("multiplayer");
        crate::example_game_tests::copy(&example("multiplayer"), &project);
        let rules = project.join("game/data/match.txt");
        let text =
            std::fs::read_to_string(&rules).unwrap() + &format!("menu no\nmode {mode}\nbots 0\ncountdown 0\n");
        std::fs::write(rules, text).unwrap();
        let file = project.join("maps/crossfire.json");
        let mut map = fio_json::parse(&std::fs::read_to_string(&file).unwrap()).unwrap();
        let add = |map: &mut Value, list: &str, what: &str| {
            let list = map.as_object_mut().unwrap().get_mut(list).unwrap();
            let Value::Array(list) = list else { panic!() };
            list.push(fio_json::parse(what).unwrap());
        };
        let nav: Value = fio_json::parse(
            &std::fs::read_to_string(project.join("navigation/crossfire.json")).unwrap(),
        )
        .unwrap();
        let first = |key: &str| {
            nav.get("meshes").unwrap().as_array().unwrap()[0]
                .get(key)
                .unwrap()
                .as_array()
                .unwrap()[0]
                .clone()
        };
        let link = first("links")
            .get("id")
            .unwrap()
            .as_str()
            .unwrap()
            .to_string();
        add(
            &mut map,
            "brushes",
            r#"{"id": "6b1f0a5e-0a53-4b55-9d8e-3f6f1c1f0001", "name": "Fence", "pos": [600, 64, 600], "size": [200, 128, 8]}"#,
        );
        for (n, name, brush, way) in [
            (2, "Flags on", "Show", "Disable"),
            (3, "Flags off", "Hide", "Enable"),
        ] {
            add(
                &mut map,
                "things",
                &format!(
                    r#"{{"type": "logic_relay", "pos": [0, 40, {n}], "properties": {{"type": "logic_relay", "name": "{name}", "id": "6b1f0a5e-0a53-4b55-9d8e-3f6f1c1f000{n}", "io_enabled": true}},
                "io_connections": [{{"output": "OnTrigger", "target": "Fence group", "input": "{brush}"}}, {{"output": "OnTrigger", "target": "{link}", "input": "{way}"}}]}}"#
                ),
            );
        }
        let groups = r#"[{"id": "6b1f0a5e-0a53-4b55-9d8e-3f6f1c1f0004", "name": "Fence group", "ids": ["6b1f0a5e-0a53-4b55-9d8e-3f6f1c1f0001"]}]"#;
        map.as_object_mut()
            .unwrap()
            .insert("visgroups", fio_json::parse(groups).unwrap());
        std::fs::write(&file, fio_json::dumps_compact(&map)).unwrap();
        let out = dir.join("fence.fiopak");
        let mut a = crate::example_game_tests::app(&dir, Some(&file));
        a.export_package(out.clone());
        let ctx = egui::Context::default();
        while a.ui.export.exporting() {
            std::thread::sleep(std::time::Duration::from_millis(5));
            a.poll_export(&ctx);
        }
        drop(a);
        let mut a = play(&dir, &out);
        run(&mut a, 30);
        // Whether one gets through there, and whether the link is shut.
        let s = a.session.as_mut().unwrap();
        s.players[0].body.pos = fio_math::Vec3::new(600.0, 96.0, 700.0);
        s.players[0].body.angle = std::f64::consts::PI;
        walks_and_shoots(&mut a, true, 60);
        let at = a.session.as_ref().unwrap().players[0].body.pos;
        assert!((at.z > 600.0) == stands && at.z < 690.0, "{mode}: {at:?}");
        let nav = a
            .session
            .as_ref()
            .unwrap()
            .monsters
            .ai
            .nav
            .as_ref()
            .unwrap();
        let on = nav.doc.meshes[0].links[0].on;
        assert_eq!(on, !stands, "{mode}");
        drop(a);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

/// Bots that are not in the match, and the flags where there are none, are
/// not to be seen.
#[test]
fn who_is_not_in_the_match_is_not_seen() {
    let _one = one_package();
    let dir = folder("multiplayer-unseen");
    let mut a = package(
        &dir,
        "crossfire",
        &[("menu", "no"), ("bots", "2"), ("time_limit", "0")],
    );
    run(&mut a, 30);
    a.sync_scene();
    let shown = |a: &App, name: &str| {
        let ObjectRef::Thing(h) = named(a, name) else {
            panic!()
        };
        let row = a.scene.entities.row(h).unwrap();
        a.scene.sprites.shows(row as u32)
    };
    let all = rows(&mut a);
    assert_eq!(all.iter().filter(|r| r.bot && !r.out).count(), 2);
    for r in all.iter().filter(|r| r.bot) {
        assert_eq!(shown(&a, &r.name), !r.out, "{}", r.name);
    }
    assert!(!shown(&a, "Red flag") && !shown(&a, "Blue flag"));
    drop(a);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Everybody begins with a pistol, and one who flies with the mouth alone;
/// after dying it is the same. With bots of both kinds half of a side fly, as
/// the menu says.
#[test]
fn who_walks_begins_with_a_pistol_and_who_flies_with_the_mouth() {
    let _one = one_package();
    let dir = folder("multiplayer-pistol");
    let rules = [
        ("menu", "no"),
        ("mixed", "yes"),
        ("bots", "6"),
        ("time_limit", "0"),
    ];
    let mut a = package(&dir, "courtyard", &rules);
    run(&mut a, 20);
    let armed = |a: &App| {
        let s = a.session.as_ref().unwrap();
        let arms = &s.players[0].arms;
        (format!("{:?}", arms.weapons), s.players[0].body.flies)
    };
    let first = armed(&a);
    assert!(
        first.0 == "[true, false, false, false, false]" && !first.1,
        "{first:?}"
    );
    let bots: Vec<String> = rows(&mut a)
        .into_iter()
        .filter(|r| r.bot && !r.out)
        .map(|r| r.name)
        .collect();
    let mut fly = 0;
    for bot in &bots {
        let has = inventory(&a, bot);
        let flies = property(&a, bot, "monster_type").unwrap().as_str() == Some("flying");
        fly += usize::from(flies);
        assert_eq!(has.contains_key("gun1"), !flies, "{bot}: {has:?}");
        assert!(
            !has.contains_key("gun2") && !has.contains_key("gun3"),
            "{bot}: {has:?}"
        );
    }
    // (You are one of a side; four and four.)
    assert!(
        bots.len() == 6 && (3..=4).contains(&fly),
        "{fly} of {}",
        bots.len()
    );
    kill_you(&mut a, &bots[0]);
    run(&mut a, 5 * SECOND);
    assert_eq!(armed(&a), first);
    // As an Angel, from the menu.
    tap(&mut a, KeyCode::KeyM);
    assert_eq!(set_to(&mut a, "BOTS ARE").as_deref(), Some("MIXED"));
    turn(&mut a, "BOTS ARE", "Less");
    press(&mut a, "Next");
    press(&mut a, "Look7");
    press(&mut a, "Play");
    run(&mut a, 20);
    let now = armed(&a);
    assert!(
        now.1 && now.0 == "[false, false, false, false, false]",
        "{now:?}"
    );
    assert_eq!(character(&a, "character"), "Angel");
    for bot in &bots {
        let kind = property(&a, bot, "monster_type").unwrap();
        assert_eq!(kind.as_str(), Some("human"), "{bot}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// The first player walks or shoots for so many ticks: how far they came, and
/// how many shots went off.
fn walks_and_shoots(a: &mut App, walks: bool, ticks: usize) -> (f64, u64) {
    use fio_sim::input::{Action, Actions, PlayerInput};
    let now = |a: &App| {
        let p = &a.session.as_ref().unwrap().players[0];
        (p.body.pos.to_array(), p.arms.shots)
    };
    let before = now(a);
    for _ in 0..ticks {
        let mut held = PlayerInput::default();
        if walks {
            held.move_z = 1.0;
        } else {
            held.actions = Actions::NONE.with(Action::Fire);
        }
        a.session.as_mut().unwrap().players[0].input.hold(held);
        run(a, 1);
    }
    a.session.as_mut().unwrap().players[0]
        .input
        .hold(PlayerInput::default());
    let after = now(a);
    let (dx, dz) = (after.0[0] - before.0[0], after.0[2] - before.0[2]);
    (dx.hypot(dz).into(), after.1 - before.1)
}

const HASTE: [f64; 3] = [800.0, 60.0, 0.0];
const NUMBERS: &str = "assets/sprites/multiplayer/count";

/// What one sees of a player's Haste: the trail, the number above the head,
/// the icon among the keys of the HUD, and the pace of walking and shooting.
fn hasty(a: &App) -> (bool, String, bool, [f64; 2]) {
    let p = &a.session.as_ref().unwrap().players[0];
    let icon = p
        .keys
        .iter()
        .any(|k| k == "assets/sprites/multiplayer/haste.png");
    let above = p.above.trim_start_matches(NUMBERS).to_string();
    (p.trail, above, icon, [p.body.speed_scale, p.arms.fires])
}

/// The owner: "Haste grants 2x movement speed and 2x firing speed. The
/// duration is 10 seconds", with a trail and a timer that go away then; "when
/// collected it is replaced with a countdown timer (from 60 to 0 - respawns at
/// 0)" and "cannot be collected" until then.
#[test]
fn haste_is_twice_as_fast_for_ten_seconds_and_back_after_sixty() {
    let _one = one_package();
    let dir = folder("multiplayer-haste");
    let mut a = package(&dir, "courtyard", &ALONE);
    run(&mut a, 4 * SECOND);
    let calm = (false, String::new(), false, [1.0, 1.0]);
    assert_eq!(hasty(&a), calm);
    // (A long straight way with nothing in it.)
    let open = [-600.0, 60.0, -900.0];
    let measures = |a: &mut App| {
        go(a, "!player", open);
        a.session.as_mut().unwrap().players[0].body.angle = 0.0;
        // (Once it is as fast as it gets.)
        walks_and_shoots(a, true, 20);
        let walked = walks_and_shoots(a, true, 30).0;
        // Ten clicks with the pistol, four a second; and the shotgun, whose
        // button is held down.
        let of = |a: &App| a.session.as_ref().unwrap().players[0].arms.shots;
        let before = of(a);
        for _ in 0..10 {
            walks_and_shoots(a, false, 1);
            run(a, 14);
        }
        let pistol = of(a) - before;
        command(a, "give !player gun2");
        a.session.as_mut().unwrap().players[0].arms.ammo = 99;
        run(a, 60);
        walks_and_shoots(a, false, 40);
        let shotgun = walks_and_shoots(a, false, 150).1;
        command(a, "take !player gun2");
        run(a, 60);
        [walked, pistol as f64, shotgun as f64]
    };
    let usual = measures(&mut a);
    assert!(
        usual[0] > 50.0 && usual[1] == 10.0 && usual[2] >= 3.0,
        "{usual:?}"
    );
    run(&mut a, 30);

    go(&mut a, "!player", HASTE);
    let taken = said(&a, "Collected");
    let begins = hasty(&a);
    assert_eq!(begins, (true, "/10.png".into(), true, [2.0, 2.0]));
    let away = |a: &App| {
        let s = a.session.as_ref().unwrap();
        let ObjectRef::Thing(h) = named(a, "Haste") else {
            panic!()
        };
        s.pickups
            .coming_back()
            .iter()
            .find(|t| t.0 == h)
            .map(|t| t.1)
    };
    let left = away(&a).unwrap();
    assert!(left > 59.8 && left <= 60.0, "{left}");
    // (It shrinks into who took it, for a moment.)
    assert_eq!(a.session.as_ref().unwrap().pickups.taken_in.len(), 1);
    let mut ran = 1;
    let before = a.session.as_ref().unwrap().ticks;
    let quick = measures(&mut a);
    ran += (a.session.as_ref().unwrap().ticks - before) as usize;
    assert!(a.session.as_ref().unwrap().pickups.taken_in.is_empty());
    let times: Vec<f64> = (0..3).map(|i| quick[i] / usual[i]).collect();
    println!("{usual:?} {quick:?}");
    assert!(
        times[..2].iter().all(|t| (t - 2.0).abs() < 0.05),
        "{quick:?} {usual:?}"
    );
    // (One shot more or less may fall into those seconds.)
    assert!(
        (quick[2] - 2.0 * usual[2]).abs() <= 1.0,
        "{quick:?} {usual:?}"
    );
    // Ten seconds, not one tick more, and the number goes down with them.
    let mut seen = vec![hasty(&a).1];
    while hasty(&a).0 {
        assert_eq!(hasty(&a).3, [2.0, 2.0]);
        if seen.last() != Some(&hasty(&a).1) {
            seen.push(hasty(&a).1);
        }
        run(&mut a, 1);
        ran += 1;
        assert!(ran < 700);
    }
    assert!((595..=605).contains(&ran), "{ran} ticks");
    assert_eq!(seen.last().unwrap(), "/1.png");
    assert_eq!(hasty(&a), calm);

    // Back at the place it is a number, and nobody can take it.
    go(&mut a, "!player", HASTE);
    while away(&a).is_some_and(|t| t > 0.05) {
        run(&mut a, 1);
        assert_eq!(hasty(&a), calm);
    }
    assert_eq!(said(&a, "Collected"), taken);
    run(&mut a, 6);
    assert!(hasty(&a).0, "it is back, and taken by who stands there");
    // Whoever dies has it no more.
    a.session.as_mut().unwrap().players[0].vitals.health = 1.0;
    command(&mut a, "hurt !player 500");
    run(&mut a, 5);
    assert_eq!(hasty(&a), calm);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A bot with Haste is as fast, for as long, and leaves a trail; a saved game
/// keeps it, and what is left of it. The word `Haste` it has learned.
#[test]
fn a_bot_has_haste_as_a_player_has() {
    let _one = one_package();
    let dir = folder("multiplayer-haste-bot");
    let (mut a, name) = one_bot(&dir);
    let has = |a: &App| {
        let of = |key: &str| property(a, &name, key);
        let bag = of("inventory").map_or(String::new(), |v| format!("{v:?}"));
        let icon = bag.contains("multiplayer/haste.png");
        assert_eq!(icon, of("trail").is_some_and(|v| v.as_bool() == Some(true)), "{bag}");
        let n = |key: &str| of(key).and_then(|v| v.as_f64()).unwrap_or(1.0);
        let trail = of("trail").is_some_and(|v| v.as_bool() == Some(true));
        let above = of("above").and_then(|v| v.as_str().map(String::from));
        (
            trail,
            above.unwrap_or_default(),
            n("speed_scale"),
            n("fire_scale"),
        )
    };
    let before = has(&a);
    assert_eq!((before.0, &*before.1, before.3), (false, "", 1.0));
    go(&mut a, "!player", [-900.0, 50.0, -900.0]);
    command(&mut a, &format!("setpos {name} 800 96 0"));
    run(&mut a, 6);
    let now = has(&a);
    assert_eq!(
        (now.0, now.1.as_str(), now.3),
        (true, "assets/sprites/multiplayer/count/10.png", 2.0)
    );
    // (It has learned a little in between, too.)
    assert!((now.2 / before.2 - 2.0).abs() < 0.06, "{now:?} {before:?}");
    run(&mut a, 3 * SECOND);
    command(&mut a, "save haste");
    let mid = everything(&mut a);
    let there = |a: &App| {
        let coming = a.session.as_ref().unwrap().pickups.coming_back().to_vec();
        (
            has(a),
            coming
                .into_iter()
                .map(|t| t.1.to_bits())
                .collect::<Vec<_>>(),
        )
    };
    let kept = there(&a);
    run(&mut a, 7 * SECOND);
    assert_eq!(has(&a).0, false);
    let on = everything(&mut a);
    command(&mut a, "load haste");
    assert_eq!((everything(&mut a), there(&a)), (mid, kept));
    run(&mut a, 7 * SECOND);
    assert_eq!(everything(&mut a), on);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Rage: for eight seconds three times the damage to others, a scream that
/// goes along, a red light and a number; and who is given more than they had
/// left is in pieces.
#[test]
fn rage_is_three_times_the_damage_for_eight_seconds() {
    let _one = one_package();
    let dir = folder("multiplayer-rage");
    // (No arena has it yet: here it lies where Haste does.)
    let file = whole_with(&dir, "courtyard", &ONE_BOT, |project| {
        let map = project.join("maps/courtyard.json");
        let text = std::fs::read_to_string(&map).unwrap();
        let text = text.replace("\"name\": \"Haste\"", "\"name\": \"Rage\"");
        std::fs::write(map, text).unwrap();
    });
    let (mut a, name) = begin_with_one_bot(play(&dir, &file));
    let raging = |a: &App| {
        let s = a.session.as_ref().unwrap();
        let p = &s.players[0];
        let icon = p.keys.iter().any(|k| k.ends_with("multiplayer/rage.png"));
        let voice = s.voices.first().map(|v| v.1.clone());
        (icon, voice.is_some(), p.glow.is_some(), !p.above.is_empty())
    };
    let hurt = |a: &mut App, by: f64| {
        // (Where there is no health to run into.)
        go(a, &name, [600.0, 96.0, -300.0]);
        command(a, &format!("setprop {name} health 100"));
        command(a, &format!("hurt {name} {by} by !player"));
        run(a, 2);
        property(a, &name, "health").and_then(|v| v.as_f64())
    };
    notarget(&mut a);
    run(&mut a, 4 * SECOND);
    assert_eq!(raging(&a), (false, false, false, false));
    let shines = property(&a, "Rage", "glow");
    assert_eq!(shines.and_then(|v| v.as_str().map(String::from)).as_deref(), Some("255 31 26"));
    assert_eq!(hurt(&mut a, 20.0), Some(80.0));
    go(&mut a, "!player", HASTE);
    run(&mut a, 6);
    assert_eq!(raging(&a), (true, true, true, true));
    go(&mut a, "!player", [-600.0, 60.0, -900.0]);
    assert_eq!(hurt(&mut a, 20.0), Some(40.0));
    // Saved and loaded it goes on, the scream too.
    command(&mut a, "save rage");
    run(&mut a, SECOND);
    command(&mut a, "load rage");
    run(&mut a, 2);
    assert_eq!(raging(&a), (true, true, true, true));
    // More than it had left: no body is left.
    let gone = |a: &App| property(a, &name, "gibbed").is_some_and(|v| v.truthy());
    hurt(&mut a, 60.0);
    run(&mut a, 2);
    assert!(gone(&a));
    assert!(!a.session.as_ref().unwrap().explosions.gibs.is_empty());
    let mut ticks = 0;
    while raging(&a).0 && ticks < 9 * SECOND {
        run(&mut a, 1);
        ticks += 1;
    }
    assert!((6 * SECOND..8 * SECOND).contains(&ticks), "{ticks}");
    assert_eq!(raging(&a), (false, false, false, false));
    std::fs::remove_dir_all(dir).unwrap();
}

/// A hit that leaves somebody at 40 below nothing leaves no body, whoever
/// deals it; and who comes back is whole again.
#[test]
fn far_more_than_enough_leaves_no_body() {
    let _one = one_package();
    let dir = folder("multiplayer-gibbed");
    let (mut a, name) = one_bot(&dir);
    let says = |a: &App, key: &str| property(a, &name, key).is_some_and(|v| v.truthy());
    for (by, gone) in [(139, false), (140, true), (139, false)] {
        assert!(!says(&a, "dead") && !says(&a, "hidden"));
        command(&mut a, &format!("setprop {name} health 100"));
        command(&mut a, &format!("hurt {name} {by} by !player"));
        run(&mut a, 3);
        assert_eq!((says(&a, "dead"), says(&a, "gibbed")), (true, gone), "{by}");
        let mut ticks = 0;
        while says(&a, "dead") && ticks < 20 * SECOND {
            run(&mut a, 1);
            ticks += 1;
        }
        run(&mut a, 4 * SECOND);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Two at one computer: each other's foes, or on one side, by the mode.
#[test]
fn two_players_fight_each_other_or_side_by_side() {
    let _one = one_package();
    let dir = folder("multiplayer-two");
    for (mode, hurt) in [("free", true), ("teams", false)] {
        let mut a = package(&dir, "courtyard", &alone(mode));
        run(&mut a, 5);
        command(&mut a, "ss");
        run(&mut a, 4 * SECOND);
        let there: Vec<_> = rows(&mut a)
            .into_iter()
            .filter(|r| !r.out)
            .map(|r| r.name)
            .collect();
        assert_eq!(there, ["You", "Player 2"]);
        // They stand face to face, and the first one fires.
        go(&mut a, "!player", [0.0, 50.0, 850.0]);
        go(&mut a, "!player2", [300.0, 50.0, 850.0]);
        for quarter in 0..4 {
            let s = a.session.as_mut().unwrap();
            s.players[0].body.angle = f64::from(quarter) * std::f64::consts::FRAC_PI_2;
            s.players[0].body.pitch = 0.0;
            assert!(s.click());
            run(&mut a, 80);
        }
        let health = a.session.as_ref().unwrap().players[1].vitals.health;
        assert_eq!(health < 100.0, hurt, "{mode}: {health}");
        command(&mut a, "hurt !player2 1000 by !player");
        run(&mut a, 3);
        assert_eq!(
            (row(&mut a, "You").frags, row(&mut a, "Player 2").deaths),
            if hurt { (1, 1) } else { (0, 0) },
            "{mode}"
        );
        // One of them leaves.
        command(&mut a, "ss");
        run(&mut a, 2 * SECOND);
        assert!(row(&mut a, "Player 2").out);
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Whoever watches is in no match: nothing hurts them, nothing is theirs.
#[test]
fn who_watches_flies_about_unseen_and_comes_back() {
    let _one = one_package();
    let dir = folder("multiplayer-watch");
    let mut a = package(
        &dir,
        "courtyard",
        &[
            ("menu", "no"),
            ("bots", "3"),
            ("time_limit", "0"),
            ("frag_limit", "0"),
        ],
    );
    run(&mut a, SECOND);
    tap(&mut a, KeyCode::KeyV);
    let me = |a: &App| {
        let p = &a.session.as_ref().unwrap().players[0];
        (
            p.vitals.notarget,
            p.arms.active_id().is_some(),
            p.vitals.health,
        )
    };
    assert_eq!(me(&a), (true, false, 100.0));
    assert!(row(&mut a, "You").out);
    // It begins where the arena's camera is, looking as that does.
    let ObjectRef::Thing(camera) = named(&a, "Overlook") else {
        panic!()
    };
    let t = &a.ed.world.things;
    let r = t.row(camera).unwrap();
    let there = fio_sim::views::eye(t.pos[r].to_array(), &t.props[r]);
    let seen = a.session.as_ref().unwrap().eye_now();
    let far = fio_math::DVec3::from(seen.pos).distance(there.pos.into());
    assert!(far < 1.0, "{:?} {:?}", seen.pos, there.pos);
    let along = fio_math::DVec3::from(seen.dir()).dot(there.dir().into());
    assert!(along > 0.9999, "{along}");
    go(&mut a, "!player", [0.0, 400.0, 0.0]);
    run(&mut a, 40 * SECOND);
    assert!(
        a.session.as_ref().unwrap().players[0].body.pos.y > 399.0,
        "it flies"
    );
    command(&mut a, "hurt !player 1000");
    run(&mut a, 2);
    assert_eq!(me(&a), (true, false, 100.0));
    assert!(
        rows(&mut a).iter().any(|r| r.deaths > 0),
        "the others fight on"
    );
    tap(&mut a, KeyCode::KeyV);
    run(&mut a, 30);
    assert_eq!(me(&a), (false, true, 100.0));
    assert!(!row(&mut a, "You").out && a.session.as_ref().unwrap().players[0].body.pos.y < 120.0);
    std::fs::remove_dir_all(dir).unwrap();
}

/// From the menu straight to a match of the bots' own, in the arena that is
/// chosen there, and with somebody to see where no bots were chosen.
#[test]
fn a_match_of_bots_is_spectated_from_the_menu() {
    let _one = one_package();
    let dir = folder("multiplayer-spectate");
    let mut a = package(&dir, "courtyard", &[("bots", "0")]);
    run(&mut a, 10);
    press(&mut a, "Host");
    let label = on_screen(&mut a, "Menu", "Watch");
    assert_eq!(label.as_deref(), Some("SPECTATE"));
    press(&mut a, "Watch");
    run(&mut a, 90 * SECOND);
    let all = rows(&mut a);
    let bots = all.iter().filter(|r| r.bot && !r.out).count();
    assert_eq!(bots, 2, "{all:?}");
    assert!(row(&mut a, "You").out);
    let p = &a.session.as_ref().unwrap().players[0];
    assert!(p.vitals.notarget && p.arms.active_id().is_none() && p.vitals.health == 100.0);
    assert!(all.iter().any(|r| r.deaths > 0), "they fight: {all:?}");
    // V: into the match, with the bots.
    tap(&mut a, KeyCode::KeyV);
    run(&mut a, 30);
    assert!(!row(&mut a, "You").out);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A match that is over is seen from the arena's camera, behind the scores;
/// the next one, and a saved one gone back to, as each is.
#[test]
fn a_match_that_is_over_is_seen_from_the_arenas_camera() {
    let _one = one_package();
    let dir = folder("multiplayer-end");
    for arena in ["courtyard", "crossfire", "CTF_Fortress"] {
        let rules = [("menu", "no"), ("bots", "2"), ("time_limit", "3")];
        let mut a = package(&dir, arena, &rules);
        run(&mut a, SECOND);
        let seen = |a: &App| a.session.as_ref().unwrap().cutscene.views.camera();
        assert_eq!(seen(&a), None);
        run(&mut a, 3 * SECOND);
        let ObjectRef::Thing(camera) = named(&a, "Overlook") else {
            panic!()
        };
        assert_eq!(seen(&a), Some(camera), "{arena}");
        assert!(a.session.as_ref().unwrap().cutscene.takes_view());
        // (`R` begins again.)
        tap(&mut a, KeyCode::KeyR);
        run(&mut a, 5);
        assert_eq!(seen(&a), None, "{arena}");
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// A match gone back to goes as it went, whatever the number of threads.
#[test]
fn a_saved_match_for_the_flags_goes_on_the_same_with_one_worker_and_eight() {
    let _one = one_package();
    let dir = folder("multiplayer-same");
    let file = package_of(
        &dir,
        "multiplayer",
        "crossfire",
        &[("menu", "no"), ("mode", "flags"), ("bots", "6")],
    );
    let went = |workers: usize| {
        fio_par::with_threads(workers, || {
            let mut a = play(&dir, &file);
            // (Until somebody has a flag.)
            while !state(&mut a)
                .lines()
                .any(|l| l.starts_with("flag") && l.split('\t').nth(4) == Some("1"))
            {
                run(&mut a, 1);
            }
            command(&mut a, "save mid");
            let mid = everything(&mut a);
            run(&mut a, 40 * SECOND);
            let on = everything(&mut a);
            assert!(rows(&mut a).iter().any(|r| r.deaths > 0) && on != mid);
            command(&mut a, "load mid");
            assert_eq!(everything(&mut a), mid, "{workers} workers, as loaded");
            run(&mut a, 40 * SECOND);
            assert_eq!(everything(&mut a), on, "{workers} workers, after it");
            on
        })
    };
    assert_eq!(went(1), went(8));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Prints how long plays go: `FIO_LONG_MAP`, `FIO_LONG_RULES`
/// ("mode teams,bots 8") and `FIO_LONG_SECONDS`.
#[test]
#[ignore = "a long play, to look at"]
fn a_long_play_in_an_arena() {
    let _one = one_package();
    let var = |name, or: &str| std::env::var(name).unwrap_or(or.into());
    let map = var("FIO_LONG_MAP", "courtyard");
    let dir = folder(&format!("multiplayer-long-{map}"));
    let rules = var("FIO_LONG_RULES", "");
    let mut all = vec![("menu", "no")];
    all.extend(rules.split(',').filter_map(|r| r.trim().split_once(' ')));
    let file = whole(&dir, &map, &all);
    let mut a = play(&dir, &file);
    for second in 1..=var("FIO_LONG_SECONDS", "120").parse().unwrap() {
        run(&mut a, SECOND);
        assert!(
            a.session
                .as_ref()
                .unwrap()
                .game
                .as_ref()
                .is_some_and(|g| g.running()),
            "{}",
            a.ui.status
        );
        if second % var("FIO_LONG_EACH", "20").parse::<i32>().unwrap() == 0 {
            println!("{second} {:?}", on_screen(&mut a, "Clock", "leader"));
            for r in rows(&mut a).iter().filter(|r| !r.out) {
                println!(
                    "   {} t{} {}/{}/{} at {:.0?}",
                    r.name, r.team, r.frags, r.deaths, r.captures, r.at
                );
            }
            println!(
                "   {}",
                state(&mut a)
                    .lines()
                    .filter(|l| l.starts_with("flag"))
                    .collect::<Vec<_>>()
                    .join(" | ")
            );
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// The arenas' Humans meshes keep a heat map; the bots go by it, and by how
/// they fared, when they see nobody, and have their own senses meanwhile.
/// What each has learned is its own, and outlasts the match, and Fio.
#[test]
fn bots_learn_where_an_arena_is_busy() {
    let _one = one_package();
    let dir = folder("multiplayer-learn");
    let rules = [
        &ALONE[..1],
        &[("bots", "4"), ("time_limit", "0"), ("frag_limit", "0")],
        &[("practised", "no"), ("mixed", "no")],
    ]
    .concat();
    let mut a = package(&dir, "courtyard", &rules);
    let busy = |a: &mut App| -> usize {
        let state = state(a);
        let heat = |l: &str| l.split('\t').next_back()?.parse::<f64>().ok();
        let places = state.lines().filter_map(|l| l.strip_prefix("busy\t"));
        places.filter_map(heat).filter(|h| *h > 0.2).count()
    };
    run(&mut a, 1);
    let first = minds(&mut a);
    assert_eq!((busy(&mut a), first.len()), (0, 8), "{first:?}");
    let nothing = |m: &Knows| {
        m.keys()
            .all(|k| k.starts_with("knows ") || k == "visited courtyard")
    };
    assert!(
        first.values().all(nothing),
        "it begins knowing nothing: {first:?}"
    );
    let mut prowled = 0;
    let mut heard = 0;
    // (Five minutes: only late in them is any place known to be busy.)
    for _ in 0..300 {
        run(&mut a, SECOND);
        let state = state(&mut a);
        for l in state.lines().filter_map(|l| l.strip_prefix("fighter\t")) {
            let w: Vec<&str> = l.split('\t').collect();
            let wants: u8 = w[11].parse().unwrap();
            if w[1] != "1" || w[6] != "0" || w[7] != "-1" || !(246..=253).contains(&wants) {
                continue;
            }
            prowled += 1;
            let ObjectRef::Thing(h) = a.ed.world.lookup_id(w[0]).unwrap() else {
                panic!()
            };
            let t = &a.ed.world.things;
            let p = &t.props[t.row(h).unwrap()];
            let says = |key: &str| p.get(key).is_some_and(fio_json::Value::truthy);
            heard += i32::from(says("can_hear") && says("seeks_pickups") && says("walk_to"));
        }
    }
    let fights = |all: &Minds| -> u32 {
        let near = |k: &str| k.starts_with("won near ") || k.starts_with("lost near ");
        let of = all.values().flatten();
        of.filter(|(k, _)| near(k)).map(|(_, n)| n).sum()
    };
    let known = minds(&mut a);
    assert!(busy(&mut a) >= 4 && fights(&known) >= 6, "{known:?}");
    assert!(
        // (They shoot and bite faster than they once did, so fight more of the
        // time and prowl less of it.)
        prowled >= 10 && heard * 10 > prowled * 6,
        "{heard} of {prowled}"
    );
    // Each has its own, and has played as long.
    let played: Vec<&Knows> = known
        .values()
        .filter(|m| m.contains_key("experience"))
        .collect();
    assert_eq!(played.len(), 4);
    assert!(played
        .iter()
        .all(|m| m["experience"] == 5 && m["knowledge courtyard"] == 5));
    assert!(played.windows(2).any(|w| w[0] != w[1]));
    // Another match in the same arena goes on with what they know.
    tap(&mut a, KeyCode::KeyR);
    run(&mut a, 6 * SECOND);
    let more = |had: &Minds, now: &Minds| {
        had.iter().all(|(who, m)| {
            let keep = |k: &str| k.starts_with("knows ") || k.starts_with("experience");
            m.iter()
                .all(|(k, n)| !keep(k) || now[who].get(k).is_some_and(|m| m >= n))
        })
    };
    let again = minds(&mut a);
    assert!(more(&known, &again) && fights(&again) >= 6, "{again:?}");
    let visits = |all: &Minds| {
        all.values()
            .filter_map(|m| m.get("visited courtyard"))
            .copied()
            .max()
    };
    assert_eq!((visits(&known), visits(&again)), (Some(1), Some(2)));

    // And so does another play, in a Fio that was closed in between: all
    // that they knew when Fio was last given it, five seconds ago at most.
    run(&mut a, 5 * SECOND);
    a.toggle_play();
    drop(a);
    let file = dir.join("multiplayer.fiopak");
    let mut a = play(&dir, &file);
    run(&mut a, 5 * SECOND + 5);
    let had = minds(&mut a);
    assert!(more(&again, &had) && fights(&had) >= 6, "{had:?}");
    assert_eq!(visits(&had), Some(3));
    assert!(busy(&mut a) >= 1);
    a.toggle_play();
    drop(a);
    // Its file deleted, the game has forgotten.
    let kept: Vec<PathBuf> = files_below(&dir)
        .into_iter()
        .filter(|f| f.to_string_lossy().contains(crate::persistence::REMEMBERED))
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    std::fs::remove_file(&kept[0]).unwrap();
    let mut a = play(&dir, &file);
    let none = minds(&mut a);
    assert!(busy(&mut a) == 0 && none.values().all(nothing), "{none:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// What a bot knows, as items; and that of each.
type Knows = std::collections::BTreeMap<String, u32>;
type Minds = std::collections::BTreeMap<String, Knows>;

fn minds(a: &mut App) -> Minds {
    let state = state(a);
    let mut all = Minds::new();
    let mut who = String::new();
    for l in state.lines() {
        let w: Vec<&str> = l.split('\t').collect();
        match w[..] {
            ["fighter", _, bot, ..] => {
                who = if bot == "1" {
                    w[18].trim_end().into()
                } else {
                    String::new()
                };
                if bot == "1" {
                    all.insert(who.clone(), Knows::new());
                }
            }
            ["knows", n, item] if !who.is_empty() => {
                let to = all.get_mut(&who).unwrap();
                to.insert(item.into(), n.parse().unwrap());
            }
            _ => {}
        }
    }
    all
}

/// The lines of bot `name` in the game's state, but for the first.
fn lines_of(a: &mut App, name: &str) -> (Vec<String>, Vec<String>) {
    let state = state(a);
    let mut all = state.lines().skip_while(|l| {
        let w: Vec<&str> = l.split('\t').collect();
        !(w[0] == "fighter" && w[18].trim_end() == name)
    });
    let first = all.next().unwrap().split('\t').map(String::from).collect();
    let own = all.take_while(|l| !l.starts_with("fighter\t"));
    (first, own.map(String::from).collect())
}

fn property(a: &App, name: &str, key: &str) -> Option<fio_json::Value> {
    let ObjectRef::Thing(h) = named(a, name) else {
        panic!()
    };
    let t = &a.ed.world.things;
    t.props[t.row(h).unwrap()].get(key).cloned()
}

fn inventory(a: &App, name: &str) -> Knows {
    let all = property(a, name, "inventory").unwrap();
    let all = all.as_object().unwrap().iter();
    all.map(|(k, n)| (k.as_str().into(), n.as_i64().unwrap() as u32))
        .collect()
}

/// A bot that is there in a match of its own, and the player beside it.
fn one_bot(dir: &Path) -> (App, String) {
    begin_with_one_bot(package(dir, "courtyard", &ONE_BOT))
}

const ONE_BOT: [(&str, &str); 6] = [
    ALONE[0],
    ALONE[2],
    ALONE[3],
    ("bots", "1"),
    ("frag_limit", "0"),
    ("practised", "no"),
];

fn begin_with_one_bot(mut a: App) -> (App, String) {
    run(&mut a, 4 * SECOND);
    let name = rows(&mut a)
        .into_iter()
        .find(|r| r.bot && !r.out)
        .unwrap()
        .name;
    (a, name)
}

/// No bot sees the players, or they do again (it toggles): who stands about
/// is soon dead else.
fn notarget(a: &mut App) {
    command(a, "notarget");
}

/// The bot stands where it is and looks that way (0: to +z).
fn looks(a: &mut App, name: &str, angle: f64) {
    let ObjectRef::Thing(h) = named(a, name) else {
        panic!()
    };
    let angle = fio_json::Value::Float(angle);
    a.ed.world.set_thing_property(h, "angle", angle);
    let nowhere = fio_json::Value::Str("".into());
    a.ed.world.set_thing_property(h, "walk_to", nowhere);
}

/// The bot kills the player before it: a shot of its meets only by its luck,
/// and once it has them in view.
fn kill_you(a: &mut App, name: &str) {
    let had = row(a, "You").deaths;
    go(a, name, [600.0, 96.0, -300.0]);
    go(a, "!player", [600.0, 50.0, 0.0]);
    for _ in 0..60 {
        command(a, &format!("hurt !player 1000 by {name}"));
        for _ in 0..SECOND / 4 {
            looks(a, name, 0.0);
            run(a, 1);
        }
        if row(a, "You").deaths > had {
            return;
        }
    }
    panic!("not one shot met");
}

/// No bot knows what it has not seen or heard: not who is behind it or a
/// wall, nor where a pickup lies.
#[test]
fn a_bot_knows_only_what_it_sees_and_hears() {
    let _one = one_package();
    let dir = folder("multiplayer-senses");
    let (mut a, name) = one_bot(&dir);
    // The bot stands still, looking the way of -z (or `angle`).
    let mut knows = |bot: [f64; 3], angle: f64, player: [f64; 3]| {
        go(&mut a, "!player", [900.0, 50.0, 900.0]);
        go(&mut a, &name, [-900.0, 96.0, -900.0]);
        command(&mut a, &format!("speed {name} 0"));
        // (Until it has forgotten the player.)
        run(&mut a, 90);
        go(&mut a, &name, bot);
        go(&mut a, "!player", player);
        let last = |a: &mut App| {
            let own = lines_of(a, &name).1;
            // (The player is fighter 8, after the eight bots.)
            own.into_iter().find(|l| l.starts_with("last\t8\t"))
        };
        let had = last(&mut a);
        for _ in 0..30 {
            looks(&mut a, &name, angle);
            run(&mut a, 1);
        }
        let seen = last(&mut a) != had;
        seen
    };
    let (north, south) = ([0.0, 96.0, -400.0], [0.0, 50.0, 400.0]);
    // The middle block is between them.
    assert!(!knows(north, 0.0, south), "through a wall");
    // Nothing is between these two: before it, and behind it.
    let (here, there) = ([600.0, 96.0, -400.0], [600.0, 50.0, 300.0]);
    assert!(knows(here, 0.0, there), "before its eyes");
    assert!(!knows(here, 180.0, there), "behind its back");
    // It hears steps that near, but not through the block.
    assert!(knows(here, 180.0, [600.0, 50.0, -250.0]), "steps");
    assert!(
        !knows([0.0, 96.0, -125.0], 180.0, [0.0, 50.0, 125.0]),
        "steps behind a wall"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// What a bot knows is in its inventory, after it was killed too; wires can
/// teach it and have it forget.
#[test]
fn a_bot_carries_what_it_knows() {
    let _one = one_package();
    let dir = folder("multiplayer-carries");
    let (mut a, name) = one_bot(&dir);
    notarget(&mut a);
    command(&mut a, &format!("fire {name} GiveItem aggro You 4"));
    command(
        &mut a,
        &format!("fire {name} GiveItem knows Rocket Launcher 2"),
    );
    // (It looks at what it has every five seconds.)
    run(&mut a, 6 * SECOND);
    let knew = minds(&mut a)[&name].clone();
    assert_eq!(knew["aggro You"], 4);
    assert!(knew["knows Rocket Launcher"] >= 2 && knew["visited courtyard"] == 1);
    command(&mut a, &format!("hurt {name} 1000 by !player"));
    run(&mut a, 5);
    let hated = minds(&mut a)[&name].clone();
    assert_eq!(hated["aggro You"], 5, "for this one too");
    assert_eq!(
        hated.keys().filter(|k| k.starts_with("lost near ")).count(),
        1
    );
    // Back, with all of it, and what the map gives it.
    run(&mut a, 4 * SECOND);
    assert!(!row(&mut a, &name).out);
    let has = inventory(&a, &name);
    let knows = minds(&mut a)[&name].clone();
    assert!(
        knows.iter().all(|(k, n)| has.get(k) == Some(n)),
        "{knows:?} {has:?}"
    );
    assert!(
        has.contains_key("gun1") && !knows.contains_key("gun1"),
        "{has:?}"
    );
    // It has paid them back once. (Not each of its shots meets.)
    notarget(&mut a);
    kill_you(&mut a, &name);
    assert_eq!(minds(&mut a)[&name]["aggro You"], 4);
    command(&mut a, &format!("fire {name} TakeItem aggro You 4"));
    run(&mut a, 6 * SECOND);
    assert!(!minds(&mut a)[&name].contains_key("aggro You"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// What a bot was almost at is taken before its eyes: the dice say whether
/// it wants revenge.
#[test]
fn a_bot_may_want_revenge_for_what_was_stolen() {
    let _one = one_package();
    let dir = folder("multiplayer-revenge");
    let (mut a, name) = one_bot(&dir);
    let line = format!("Diceroll: {name} wants revenge on You: ");
    let health = {
        let ObjectRef::Thing(h) = named(&a, "Health West") else {
            panic!()
        };
        let t = &a.ed.world.things;
        let id = t.props[t.row(h).unwrap()].get("id");
        id.unwrap().as_str().unwrap().to_string()
    };
    let (mut won, mut lost) = (0, 0);
    for _ in 0..24 {
        // It is hurt and sees health, and somebody quicker.
        go(&mut a, "!player", [-800.0, 50.0, 900.0]);
        go(&mut a, &name, [-800.0, 96.0, 400.0]);
        command(&mut a, &format!("speed {name} 0"));
        command(&mut a, &format!("fire {health} Respawn"));
        command(&mut a, &format!("fire {name} GiveItem knows Health West 9"));
        for _ in 0..40 {
            looks(&mut a, &name, 0.0);
            command(&mut a, &format!("set {name} health 20"));
            run(&mut a, 1);
        }
        let before = said(&a, &line);
        let had = minds(&mut a)[&name].get("aggro You").copied().unwrap_or(0);
        a.session.as_mut().unwrap().players[0].vitals.health = 50.0;
        go(&mut a, "!player", [-800.0, 50.0, 560.0]);
        run(&mut a, 20);
        if said(&a, &line) == before {
            continue;
        }
        assert_eq!(said(&a, &line), before + 1);
        let entry =
            a.ui.console
                .entries()
                .iter()
                .rev()
                .find(|e| e.plain().contains(&line));
        let says = entry.unwrap().plain().to_string();
        let own = lines_of(&mut a, &name).1;
        let wants = own.iter().any(|l| l.starts_with("revenge\t8\t"));
        let has = minds(&mut a)[&name].get("aggro You").copied().unwrap_or(0);
        if says.contains(": SUCCESS") {
            won += 1;
            assert!(
                wants && (has == had + 1 || has == 20),
                "{says} {had} {has} {own:?}"
            );
        } else {
            lost += 1;
            assert!(
                says.contains(": FAILED") && has == had,
                "{says} {had} {has}"
            );
        }
        // Killed, they are even: it wants no more.
        kill_you(&mut a, &name);
        // (A click brings the player back.)
        run(&mut a, 2 * SECOND);
        a.shot = true;
        frames(&mut a, 2 * SECOND);
        let own = lines_of(&mut a, &name).1;
        assert!(!own.iter().any(|l| l.starts_with("revenge\t")), "{own:?}");
    }
    assert!(won > 0 && lost > 0, "{won} {lost}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// Who has played for a hundred hours beats who has never played, at the
/// same skill.
#[test]
fn bots_that_have_played_for_long_are_better() {
    let _one = one_package();
    let dir = folder("multiplayer-veterans");
    let rules = [
        &ALONE[..1],
        &[
            ("mode", "teams"),
            ("bots", "8"),
            ("time_limit", "0"),
            ("team_limit", "0"),
        ],
    ]
    .concat();
    let mut a = package(&dir, "crossfire", &rules);
    run(&mut a, 6 * SECOND);
    let team = |a: &mut App, t| -> Vec<Row> {
        let all = rows(a).into_iter();
        all.filter(|r| r.bot && !r.out && r.team == t).collect()
    };
    let red = team(&mut a, 0);
    a.toggle_play();
    drop(a);
    let kept = files_below(&dir);
    let file = kept
        .iter()
        .find(|f| f.to_string_lossy().contains(crate::persistence::REMEMBERED))
        .unwrap();
    let mind = |r: &Row| {
        let knows = r#""Health West": 50, "Health East": 50, "Shotgun North": 50, "Ammo South": 50, "Rockets": 50, "Rocket Launcher": 50"#;
        format!(
            r#""{}": {{"experience": 6000, "maps": {{"crossfire": {{"visited": 300, "knowledge": 2000, "knows": {{{knows}}}}}}}}}"#,
            r.name
        )
    };
    let minds: Vec<String> = red.iter().map(mind).collect();
    let said = format!(r#"{{"minds": {{{}}}}}"#, minds.join(","));
    crate::persistence::remember(file.parent().unwrap(), &said);
    let mut a = play(&dir, &dir.join("multiplayer.fiopak"));
    run(&mut a, 300 * SECOND);
    let kills = [0, 1].map(|t| team(&mut a, t).iter().map(|r| r.frags).sum::<i32>());
    assert!(kills[0] > kills[1] + 5, "{kills:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

fn files_below(dir: &Path) -> Vec<PathBuf> {
    let all = std::fs::read_dir(dir).unwrap().flatten().map(|f| f.path());
    all.flat_map(|f| match f.is_dir() {
        true => files_below(&f),
        false => vec![f],
    })
    .collect()
}

/// A bot looks round until it comes across what it lacks, and only then goes
/// for it: a weapon, health when it is hurt, ammo when its weapon is all but
/// empty.
#[test]
fn a_bot_fetches_what_it_lacks() {
    let _one = one_package();
    let dir = folder("multiplayer-lacks");
    let (mut a, name) = one_bot(&dir);
    // (Nobody else is there.)
    tap(&mut a, KeyCode::KeyV);
    let lie = [
        "Health West",
        "Health East",
        "Shotgun North",
        "Ammo South",
        "Rockets",
        "Rocket Launcher",
    ];
    let number = |a: &App, key: &str| property(a, &name, key).and_then(|v| v.as_f64()).unwrap();
    let arms = |a: &mut App| -> u8 { lines_of(a, &name).0[10].parse().unwrap() };
    let wait = |a: &mut App, what: &str, done: &mut dyn FnMut(&mut App) -> bool| {
        for _ in 0..4 * 120 {
            run(a, SECOND / 4);
            // Never to one it has not come across.
            let wants: usize = lines_of(a, &name).0[12].parse().unwrap();
            if let Some(it) = lie.get(wants) {
                let knows = minds(a)[&name].contains_key(&format!("knows {it}"));
                assert!(knows, "{it}: {:?}", minds(a)[&name]);
            }
            if done(a) {
                return;
            }
        }
        panic!("{what}: {:?} {:?}", rows(a), number(a, "ammo"));
    };
    wait(&mut a, "both weapons", &mut |a| arms(a) == 3);
    command(&mut a, &format!("set {name} ammo 1"));
    wait(&mut a, "ammo", &mut |a| number(a, "ammo") > 1.0);
    command(&mut a, &format!("set {name} health 20"));
    wait(&mut a, "health", &mut |a| number(a, "health") > 20.0);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Nobody waits for health that somebody has taken, even where Fio's sight
/// ends at the box round something slanted and shows a bot nothing: it sees
/// that it is gone when it gets there, goes on, and is back when that is.
#[test]
fn a_bot_does_not_wait_for_health() {
    let _one = one_package();
    let dir = folder("multiplayer-health-gone");
    let file = whole_with(&dir, "courtyard", &ONE_BOT, |project| {
        let file = project.join("maps/courtyard.json");
        let text = std::fs::read_to_string(&file).unwrap();
        // (There is no other health.)
        let text = text.replace("\"Health East\"", "\"No Health\"");
        let mut map = fio_json::parse(&text).unwrap();
        let map = map.as_object_mut().unwrap();
        // A wedge in the corner: the health is in its box, not in it.
        let side = |n: [f64; 3], d: f64| {
            format!(r#"{{"n":{n:?},"d":{d},"texture":"Metal_08-512x512.png"}}"#)
        };
        let long = 580.0f64.hypot(340.0);
        let sides = [
            side([580.0 / long, 0.0, -340.0 / long], 0.0),
            side([-1.0, 0.0, 0.0], 170.0),
            side([0.0, 0.0, 1.0], 290.0),
            side([0.0, 1.0, 0.0], 128.0),
            side([0.0, -1.0, 0.0], 128.0),
        ];
        let wedge = format!(
            r#"{{"id":"wedge","name":"Wedge","pos":[-910.0,128.0,790.0],"size":[340.0,256.0,580.0],"geometry":{{"planes":[{}]}}}}"#,
            sides.join(",")
        );
        let wedge = fio_json::parse(&wedge).unwrap();
        let brushes = map.get_mut("brushes").unwrap().as_array_mut().unwrap();
        brushes.push(wedge);
        let things = map.get_mut("things").unwrap().as_array_mut().unwrap();
        things.retain(|t| {
            let of = t.as_object().unwrap().get("properties").unwrap();
            of.as_object().unwrap().get("name").and_then(|n| n.as_str()) != Some("No Health")
        });
        std::fs::write(
            &file,
            fio_json::dumps_compact(&fio_json::Value::Object(map.clone())),
        )
        .unwrap();
    });
    let (mut a, name) = begin_with_one_bot(play(&dir, &file));
    let gone = |a: &App| {
        let is = property(a, "Health West", "collect_collected");
        is.and_then(|v| v.as_bool()) == Some(true)
    };
    // The bot is next to dead and knows of it, and somebody is quicker.
    go(&mut a, &name, [-800.0, 96.0, -100.0]);
    command(&mut a, &format!("fire {name} GiveItem knows Health West 9"));
    a.session.as_mut().unwrap().players[0].vitals.health = 50.0;
    go(&mut a, "!player", [-800.0, 50.0, 560.0]);
    run(&mut a, 5);
    assert!(gone(&a));
    go(&mut a, "!player", [900.0, 50.0, -900.0]);
    // (Nobody else is there.)
    tap(&mut a, KeyCode::KeyV);
    command(&mut a, &format!("set {name} health 20"));
    let (mut there, mut waits) = (0, 0);
    for _ in 0..4 * 40 {
        run(&mut a, SECOND / 4);
        if !gone(&a) {
            break;
        }
        let at = row(&mut a, &name).at;
        let near = (at[0] + 800.0).hypot(at[2] - 560.0) < 90.0;
        there += usize::from(near);
        let wants: usize = lines_of(&mut a, &name).0[12].parse().unwrap();
        waits += usize::from(near && wants == 0);
    }
    assert!(there > 0, "it never went to see");
    assert!(
        waits <= 2,
        "it stood there for {waits} quarters of a second"
    );
    // It is back: now the bot is as well.
    let health = |a: &App| property(a, &name, "health").and_then(|v| v.as_f64());
    for _ in 0..4 * 20 {
        run(&mut a, SECOND / 4);
        if health(&a) > Some(20.0) {
            std::fs::remove_dir_all(dir).unwrap();
            return;
        }
    }
    panic!(
        "not mended: {:?} {:?}",
        rows(&mut a),
        lines_of(&mut a, &name)
    );
}

/// Bot Brains while a match goes on: what each bot has learned so
/// far, with the arena; and once Play has ended, the same from the file.
#[test]
fn the_bots_brains_are_open_to_look_at() {
    let _one = one_package();
    let dir = folder("multiplayer-brains");
    let mut a = package(
        &dir,
        "crossfire",
        &[
            ("menu", "no"),
            ("bots", "4"),
            ("time_limit", "0"),
            ("practised", "no"),
        ],
    );
    a.toggle_bot_brains();
    run(&mut a, 90 * SECOND);
    a.sync_bot_brains();
    let (live, minds, plan) = a.brains.seen();
    let minds = minds.unwrap();
    assert!(live && minds.minds.len() == 4, "{minds:?}");
    let plan = plan.unwrap();
    for m in &minds.minds {
        let here = m.on("crossfire");
        assert_eq!(
            here.facts,
            [("knowledge".to_string(), 1), ("visited".to_string(), 1)],
            "{}",
            m.name
        );
        assert!(!here.list("knows").is_empty(), "{here:?}");
        // Whatever it knows of a place is on the plan, and explained.
        for (list, of) in &here.lists {
            assert!(minds.about.contains_key(list), "{list}");
            assert!(of.iter().all(|p| plan.places.contains_key(&p.0)), "{of:?}");
        }
    }
    a.toggle_play();
    a.toggle_bot_brains();
    a.toggle_bot_brains();
    a.sync_bot_brains();
    let (live, after, _) = a.brains.seen();
    let names = |m: fio_app::minds::Minds| m.minds.into_iter().map(|m| m.name).collect::<Vec<_>>();
    assert!(!live);
    assert_eq!(names(after.unwrap()), names(minds));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Who has played in many arenas has bots that know a lot, and none of it
/// may cost the match more than Fio lets a game do in a tick.
#[test]
fn bots_that_know_many_arenas_play_on() {
    let _one = one_package();
    let dir = folder("multiplayer-much");
    let project = dir.join("multiplayer");
    crate::example_game_tests::copy(&example("multiplayer"), &project);
    courtyard(&project);
    let data = project.join("game/data");
    let places = |of: &str| {
        let one = |n: usize| format!("\"{of} {n}\":20");
        (0..20).map(one).collect::<Vec<_>>().join(",")
    };
    let page = format!(
        r#"{{"visited":9,"knowledge":45,"knows":{{{0}}},"won near":{{{0}}},"lost near":{{{0}}}}}"#,
        places("Ammo")
    );
    // (As many as all twelve can have: a book longer than 128 KB is cut.)
    let maps = (0..11).map(|n| format!("\"arena{n}\":{page}"));
    let maps = maps.collect::<Vec<_>>().join(",");
    let known = std::fs::read_to_string(data.join("practice.json")).unwrap();
    let known = fio_json::parse(&known).unwrap();
    let minds = known.get("minds").and_then(Value::as_object).unwrap();
    let mind =
        |bot: &str| format!(r#""{bot}":{{"experience":900,"maps":{{"courtyard":{page},{maps}}}}}"#);
    let minds: Vec<_> = minds.iter().map(|(bot, _)| mind(bot.as_str())).collect();
    let known = format!(r#"{{"minds":{{{}}}}}"#, minds.join(","));
    std::fs::write(data.join("practice.json"), known).unwrap();
    let rules = std::fs::read_to_string(data.join("match.txt")).unwrap();
    std::fs::write(
        data.join("match.txt"),
        rules + "\n\nmenu no\nmode free\nbots 8\n",
    )
    .unwrap();
    let map = project.join("maps/courtyard.json");
    let ed = fio_editor::Editor::open(
        &map,
        fio_editor::default_registry(None),
        crate::new_context(),
    );
    let mut a = crate::headless_app(ed.unwrap(), project);
    a.nav_map_changed();
    a.toggle_play();
    run(&mut a, 12 * 60);
    let game = a.session.as_ref().unwrap().game.as_ref().unwrap();
    assert!(game.running(), "{}", a.ui.status);
    a.toggle_play();
    let said = crate::persistence::said_in(&a.memory_file().unwrap()).expect("it is remembered");
    let mind = said.get("minds").and_then(Value::as_object).unwrap();
    let (_, mind) = mind.iter().next().unwrap();
    let maps = mind.get("maps").and_then(Value::as_object).unwrap();
    assert_eq!(maps.iter().count(), 12, "all of it is written");
    std::fs::remove_dir_all(dir).unwrap();
}

/// Frames of Play, as the window makes them.
fn frames(a: &mut App, n: usize) {
    for _ in 0..n {
        a.play_frame(1.0 / 60.0 + 1e-10);
        // (The ticks run on a thread of their own meanwhile.)
        a.sim_home();
    }
}

/// Who spectates sees through a bot's eyes, with that bot's health, weapon and
/// shots on the HUD; from behind it; and flies on from there.
#[test]
fn who_spectates_sees_what_a_bot_sees_and_has() {
    let _one = one_package();
    let dir = folder("multiplayer-eyes");
    let rules = [("menu", "no"), ("bots", "3"), ("time_limit", "0"), ("mixed", "no")];
    let mut a = package(&dir, "courtyard", &rules);
    frames(&mut a, SECOND);
    tap(&mut a, KeyCode::KeyV);
    frames(&mut a, 5);
    assert!(a.watching.on() && a.watching.at().is_none());
    a.shot = true;
    frames(&mut a, 2);
    let first = a.watching.at().expect("somebody's eyes");
    let mut looked = 0;
    for _ in 0..20 {
        frames(&mut a, 30);
        let world = &a.ed.world;
        let p = &world.things.props[world.things.row(first).unwrap()];
        let n = |k: &str| p.get(k).and_then(fio_json::Value::as_f64).unwrap_or(0.0);
        let dead = p.get("dead").is_some_and(fio_json::Value::truthy);
        let hud = &a.play_hud.state;
        assert_eq!(hud.health, if dead { 0.0 } else { n("health") });
        assert!(hud.active.is_some() && hud.ammo > 0 || dead, "{hud:?}");
        let cam = a.play_cam.unwrap();
        let row = a.scene.entities.row(first).unwrap();
        let at = a.scene.entities.pos(row);
        assert!((f64::from(cam.pos[0]) - at[0]).hypot(f64::from(cam.pos[2]) - at[2]) < 0.1);
        looked += usize::from(!dead);
    }
    assert!(looked > 5 && a.scene.watched == Some(first));
    // From behind: the one it is, seen from some way off.
    let space = |a: &mut App| {
        a.keys.insert(KeyCode::Space);
        frames(a, 2);
        a.keys.remove(&KeyCode::Space);
        frames(a, 2);
    };
    space(&mut a);
    frames(&mut a, SECOND);
    assert_eq!((a.watching.at(), a.scene.watched), (Some(first), None));
    a.shot = true;
    frames(&mut a, 2);
    assert!(a.watching.at().is_some_and(|h| h != first), "the next one");
    a.press_use();
    frames(&mut a, 2);
    assert_eq!(a.watching.at(), Some(first), "the one before");
    let cam = a.play_cam.unwrap().pos;
    space(&mut a);
    assert_eq!(a.watching.at(), None);
    let eye = a.session.as_ref().unwrap().eye_now().pos;
    let far = (0..3)
        .map(|k| (eye[k] - f64::from(cam[k])).powi(2))
        .sum::<f64>()
        .sqrt();
    assert!(far < 60.0, "{far}");
    tap(&mut a, KeyCode::KeyV);
    frames(&mut a, 30);
    assert!(!a.watching.on() && a.play_hud.state.health == 100.0);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A player runs, and walks with Shift; bots run too.
#[test]
fn everybody_runs() {
    let _one = one_package();
    let dir = folder("multiplayer-run");
    let rules = [
        ("menu", "no"),
        ("bots", "4"),
        ("time_limit", "0"),
        ("protection", "100"),
    ];
    let mut a = package(&dir, "courtyard", &rules);
    frames(&mut a, SECOND);
    let fastest = |a: &mut App, shift: bool| {
        a.keys.insert(KeyCode::KeyW);
        if shift {
            a.keys.insert(KeyCode::ShiftLeft);
        }
        let mut most = 0.0f64;
        for _ in 0..40 {
            frames(a, 1);
            let v = a.session.as_ref().unwrap().players[0].body.velocity;
            most = most.max(f64::from(v.x).hypot(f64::from(v.z)));
        }
        a.keys.clear();
        frames(a, 40);
        most
    };
    let (runs, walks) = (fastest(&mut a, false), fastest(&mut a, true));
    assert!(
        (280.0..310.0).contains(&runs) && (180.0..210.0).contains(&walks),
        "{runs} {walks}"
    );
    // The bots, by how far they get in half a second.
    let bots: Vec<_> = {
        let t = &a.ed.world.things;
        (0..t.len())
            .filter(|&r| &*t.kind[r] == "monster")
            .map(|r| t.handle(r))
            .collect()
    };
    let at = |a: &App| {
        bots.iter()
            .map(|h| a.ed.world.things.pos[a.ed.world.things.row(*h).unwrap()])
            .collect::<Vec<_>>()
    };
    let mut speeds = Vec::new();
    for _ in 0..60 {
        let was = at(&a);
        frames(&mut a, SECOND / 2);
        speeds.extend(
            at(&a)
                .iter()
                .zip(&was)
                .map(|(b, a)| (*b - *a).length() * 2.0)
                .filter(|v| (20.0..500.0).contains(v)),
        );
    }
    speeds.sort_by(f64::total_cmp);
    let (half, top) = (speeds[speeds.len() / 2], speeds[speeds.len() * 9 / 10]);
    println!("bots: half over {half:.0}, a tenth over {top:.0} units a second");
    // (As fast as the player, whoever they are. In half a second one turns,
    // too, and who is hit is thrown.)
    assert!(half > 150.0, "{half} {top}");
    assert!((285.0..306.0).contains(&top), "{half} {top}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// A rocket that meets the floor beside a bot hurts it and throws it.
#[test]
fn a_rocket_beside_somebody_hurts_and_pushes() {
    let _one = one_package();
    let dir = folder("multiplayer-rocket");
    let rules = [("menu", "no"), ("bots", "1"), ("time_limit", "0")];
    let mut a = package(&dir, "courtyard", &rules);
    frames(&mut a, 3 * SECOND);
    let bot = {
        let t = &a.ed.world.things;
        let shown = |r: &usize| &*t.kind[*r] == "monster" && !t.is_off(*r);
        t.handle((0..t.len()).find(shown).unwrap())
    };
    let look = |a: &App| {
        let t = &a.ed.world.things;
        let r = t.row(bot).unwrap();
        (
            t.pos[r],
            t.props[r]
                .get("health")
                .and_then(fio_json::Value::as_f64)
                .unwrap(),
        )
    };
    let s = a.session.as_mut().unwrap();
    s.players[0].body.angle = 0.0;
    s.players[0].body.pitch = -0.6;
    command(&mut a, "give !player gun3");
    command(&mut a, "give !player rockets 5");
    let me = a.session.as_ref().unwrap().players[0].body.pos;
    // Where the rocket comes down is some 130 in front; the bot 120 beside it.
    let id = format!(
        "{}",
        a.ed.world.things.props[a.ed.world.things.row(bot).unwrap()]
            .get("id")
            .and_then(fio_json::Value::as_str)
            .unwrap_or("Rook")
    );
    let y = look(&a).0.y;
    a.slot = Some(3);
    frames(&mut a, 60);
    // (As the shot is fired: it does not stand still.)
    command(
        &mut a,
        &format!("setpos {id} {} {y} {}", me.x + 120.0, me.z + 130.0),
    );
    let (from, before) = look(&a);
    a.shot = true;
    let mut fast = 0.0f64;
    let mut last = from;
    for _ in 0..25 {
        frames(&mut a, 1);
        let at = look(&a).0;
        fast = fast.max((at - last).length() * 60.0);
        last = at;
    }
    let after = look(&a).1;
    let blasts = a.session.as_ref().unwrap().gunfire.projectile_blasts;
    println!(
        "rocket: {blasts} blasts, health {before} to {after}, at most {fast:.0} units a second"
    );
    assert!(blasts > 0 && after < before - 15.0, "{before} {after}");
    assert!(fast > 340.0, "thrown, not only running: {fast}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// A rocket at one's own feet, with a jump, gets a player far higher than a
/// jump does, for some of their health.
#[test]
fn a_player_jumps_by_a_rocket() {
    let _one = one_package();
    let dir = folder("multiplayer-rocket-jump");
    let rules = [("menu", "no"), ("bots", "0"), ("time_limit", "0")];
    let mut a = package(&dir, "courtyard", &rules);
    frames(&mut a, 3 * SECOND);
    command(&mut a, "give !player gun3");
    command(&mut a, "give !player rockets 5");
    a.slot = Some(3);
    frames(&mut a, 60);
    let up = |a: &App| f64::from(a.session.as_ref().unwrap().players[0].body.pos.y);
    let floor = up(&a);
    let highest = |a: &mut App, rocket: bool| {
        a.session.as_mut().unwrap().players[0].body.pitch = -1.5;
        a.keys.insert(KeyCode::Space);
        a.shot = rocket;
        let mut top = 0.0f64;
        for i in 0..150 {
            frames(a, 1);
            if i == 3 {
                a.keys.clear();
            }
            top = top.max(up(a) - floor);
        }
        top
    };
    let (jump, rocket) = (highest(&mut a, false), highest(&mut a, true));
    let health = a.session.as_ref().unwrap().players[0].vitals.health;
    println!("jump {jump:.0}, by a rocket {rocket:.0} units, health {health}");
    assert!(jump < 60.0 && rocket > 250.0, "{jump} {rocket}");
    assert!((40.0..75.0).contains(&health), "{health}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// Killed by one that flies, it is their projectile.
#[test]
fn who_dies_by_a_flyer_reads_so_too() {
    let _one = one_package();
    let dir = folder("multiplayer-dead-flyer");
    let rules = [
        ("menu", "no"),
        ("bots", "7"),
        ("time_limit", "0"),
        ("mixed", "yes"),
    ];
    let mut a = package(&dir, "courtyard", &rules);
    run(&mut a, 2 * SECOND);
    let names: Vec<String> = rows(&mut a).into_iter().filter(|r| r.bot).map(|r| r.name).collect();
    let flies = |n: &&String| property(&a, n, "monster_type").unwrap().as_str() == Some("flying");
    let bot = names.iter().find(flies).expect("somebody flies").clone();
    let state = state(&mut a);
    let line = |l: &&str| l.starts_with("fighter\t") && l.contains(&bot);
    let id = state.lines().find(line).unwrap().split('\t').nth(1).unwrap();
    for _ in 0..50 {
        if !a.watching.dying() {
            command(&mut a, &format!("hurt !player 500 by {id} with projectile"));
            frames(&mut a, 6);
        }
    }
    let said = format!("Killed by {bot} with Projectile");
    assert_eq!(a.watching.death(), Some(&*said));
    std::fs::remove_dir_all(dir).unwrap();
}

/// Who dies reads who did it and with what, and is told no more once back.
/// What a hit took is over the head of whoever it hit; no ? and ! there.
#[test]
fn who_dies_reads_who_did_it_and_with_what() {
    let _one = one_package();
    let dir = folder("multiplayer-dead");
    let rules = [("menu", "no"), ("bots", "1"), ("time_limit", "0"), ("mixed", "no")];
    let mut a = package(&dir, "courtyard", &rules);
    run(&mut a, 4 * SECOND);
    let s = a.session.as_ref().unwrap();
    assert!(s.no_alert_marks && s.hurt_numbers.on);
    let bot = rows(&mut a).into_iter().find(|r| r.bot).unwrap().name;
    let state = state(&mut a);
    let line = |l: &str| l.starts_with("fighter\t") && l.contains(&bot);
    let id = state.lines().find(|l| line(l)).unwrap();
    let id = id.split('\t').nth(1).unwrap();
    command(&mut a, &format!("hurt {id} 14"));
    run(&mut a, 2);
    let took: Vec<_> = a.session.as_ref().unwrap().hurt_numbers.shown().collect();
    assert!(took.iter().any(|(_, l)| l[0].took == 14), "{took:?}");
    assert!(!a.watching.dying());
    // (A bot's shot may miss.)
    for _ in 0..50 {
        if !a.watching.dying() {
            command(&mut a, &format!("hurt !player 500 by {id} with bullet"));
            frames(&mut a, 6);
        }
    }
    let said = format!("Killed by {bot} with Pistol");
    assert_eq!(a.watching.death(), Some(&*said));
    assert!(a.watching.at().is_some());
    // They stay dead until they click.
    frames(&mut a, 8 * SECOND);
    assert!(a.watching.dying());
    a.shot = true;
    frames(&mut a, 30);
    let s = a.session.as_ref().unwrap();
    assert!(!a.watching.dying() && s.players[0].vitals.health == 100.0);
}

/// Who spectates goes up with Space and down with C, and where they look; also
/// after they have looked through somebody's eyes.
#[test]
fn who_spectates_goes_up_and_down() {
    let _one = one_package();
    let dir = folder("multiplayer-updown");
    let rules = [("menu", "no"), ("bots", "3"), ("time_limit", "0")];
    let mut a = package(&dir, "courtyard", &rules);
    frames(&mut a, SECOND);
    tap(&mut a, KeyCode::KeyV);
    frames(&mut a, 5);
    let up = |a: &App| a.session.as_ref().unwrap().players[0].body.pos.y;
    let rises = |a: &mut App, key: KeyCode| {
        let from = up(a);
        a.keys.insert(key);
        frames(a, 30);
        a.keys.clear();
        frames(a, 5);
        up(a) - from
    };
    let goes = |a: &mut App| {
        assert!(a.watching.at().is_none());
        let by = [KeyCode::Space, KeyCode::KeyC].map(|key| rises(a, key));
        assert!(by[0] > 100.0 && by[1] < -100.0, "{by:?}");
        a.session.as_mut().unwrap().players[0].body.pitch = 1.0;
        let by = rises(a, KeyCode::KeyW);
        assert!(by > 80.0, "where they look: {by}");
        let at = up(a);
        frames(a, 30);
        assert_eq!(up(a), at, "and stay there");
    };
    goes(&mut a);
    a.shot = true;
    frames(&mut a, 5);
    assert!(a.watching.at().is_some());
    for _ in 0..2 {
        a.keys.insert(KeyCode::Space);
        frames(&mut a, 2);
        a.keys.clear();
        frames(&mut a, 2);
    }
    goes(&mut a);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Whom the dead and who spectates follow is seen from all eight sides as the
/// camera goes round them.
#[test]
fn who_is_followed_is_seen_from_every_side() {
    let _one = one_package();
    let dir = folder("multiplayer-sides");
    let rules = [("menu", "no"), ("bots", "1"), ("time_limit", "0"), ("mixed", "no")];
    let mut a = package(&dir, "courtyard", &rules);
    run(&mut a, 4 * SECOND);
    let bot = rows(&mut a).into_iter().find(|r| r.bot).unwrap().name;
    let state = state(&mut a);
    let line = |l: &&str| l.starts_with("fighter\t") && l.contains(&bot);
    let id = state.lines().find(line).unwrap().split('\t').nth(1).unwrap();
    for _ in 0..50 {
        if !a.watching.dying() {
            command(&mut a, &format!("hurt !player 500 by {id} with bullet"));
            frames(&mut a, 6);
        }
    }
    let who = a.watching.at().expect("the killer is followed");
    let mut sides = std::collections::BTreeSet::new();
    for _ in 0..240 {
        a.mouse.0 += 20.0;
        frames(&mut a, 1);
        let all = &a.scene.entities;
        let row = all.row(who).unwrap();
        let (at, angle) = (all.pos(row), all.monster_angle(row));
        sides.insert(fio_app::sprites::view_rotation(at, angle, a.seen_from()));
        let far = (0..3).map(|k| (at[k] - a.seen_from()[k]).powi(2)).sum::<f64>().sqrt();
        assert!(far < 400.0, "it is the camera's place: {far}");
    }
    assert_eq!(sides.len(), 8, "{sides:?}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// Through a flyer's eyes the HUD is the one who plays a flyer has: health,
/// shots, something to aim with, and the icon of Haste while it lasts.
#[test]
fn a_flyer_that_is_watched_has_a_players_hud() {
    let _one = one_package();
    let dir = folder("multiplayer-flyer-hud");
    let rules = [("menu", "no"), ("mode", "flying"), ("bots", "1"), ("time_limit", "0")];
    let mut a = package(&dir, "courtyard", &rules);
    frames(&mut a, SECOND);
    let mut own = crate::hud::PlayHud::default();
    own.read(&a.ed.world, a.session.as_ref().unwrap());
    let bot = rows(&mut a).into_iter().find(|r| r.bot).unwrap().name;
    tap(&mut a, KeyCode::KeyV);
    frames(&mut a, 5);
    a.shot = true;
    frames(&mut a, 2);
    assert!(a.watching.at().is_some());
    let hud = &a.play_hud;
    assert!(hud.aims() && hud.state.health > 0.0);
    assert_eq!(hud.counts(), own.counts());
    assert!(!hud.counts().is_empty() && hud.state.keys.is_empty());
    assert!(!hud.shows_weapon() && !own.shows_weapon(), "the mouth");
    let icon = "assets/sprites/multiplayer/haste.png";
    command(&mut a, &format!("give {bot} key {icon}"));
    frames(&mut a, 5);
    assert_eq!(a.play_hud.state.keys, [icon]);
    // It takes up weapons as anybody does, and has their shots.
    command(&mut a, &format!("give {bot} gun3"));
    command(&mut a, &format!("give {bot} rockets 7"));
    frames(&mut a, 2);
    let hud = &a.play_hud;
    assert_eq!(hud.state.active, Some(2));
    assert_eq!(hud.counts(), [hud.state.ammo.to_string()]);
    assert!(hud.state.ammo >= 6 && hud.aims() && hud.shows_weapon());
    // So does the one who plays a flyer.
    tap(&mut a, KeyCode::KeyV);
    frames(&mut a, 30);
    command(&mut a, "give !player gun2");
    frames(&mut a, SECOND);
    let flies = a.session.as_ref().unwrap().players[0].body.flies;
    assert!(flies && !a.watching.on());
    assert!(a.play_hud.state.active == Some(1) && a.play_hud.shows_weapon());
    std::fs::remove_dir_all(dir).unwrap();
}

/// What the player at `place` reads there, if they see it.
pub(crate) fn seen(a: &mut App, place: usize, gui: &str, element: &str) -> Option<String> {
    let carrier = named(a, gui);
    let guis = a.session.as_mut().unwrap().screen_guis(&a.ed.world, place);
    let g = guis.iter().find(|g| g.carrier == carrier)?;
    let is = |e: &&Value| e.get("name").and_then(Value::as_str) == Some(element);
    let i = g
        .layout
        .get("elements")?
        .as_array()?
        .iter()
        .position(|e| is(&e))?;
    g.views[i].shown.then(|| g.views[i].text.clone())
}

/// On which line of the scores the player at `place` finds the mark.
pub(crate) fn marked(a: &mut App, place: usize) -> Option<usize> {
    seen(a, place, "Board", "You")?;
    let carrier = named(a, "Board");
    let guis = a.session.as_mut().unwrap().screen_guis(&a.ed.world, place);
    let g = guis.iter().find(|g| g.carrier == carrier)?;
    let all = g.layout.get("elements")?.as_array()?;
    let of = |name: &str| {
        let e = all
            .iter()
            .find(|e| e.get("name").and_then(Value::as_str) == Some(name))?;
        e.get("rect")?.as_array()?[1].as_f64()
    };
    Some(((of("You")? - of("names")?) / 36.0).round() as usize)
}

/// Each at a machine of their own (the session is told their names, as a match over
/// the network does): both have their name, each screen is about whose it is,
/// and what is the host's to do is not the guest's.
#[test]
fn each_at_their_own_machine_reads_their_own_part() {
    let _one = one_package();
    let dir = folder("multiplayer-named");
    let mut a = package(
        &dir,
        "courtyard",
        &[
            ("bots", "1"),
            ("time_limit", "0"),
            ("mixed", "no"),
            ("mode", "free"),
            ("frag_limit", "3"),
        ],
    );
    run(&mut a, 10);
    command(&mut a, "ss");
    run(&mut a, 2);
    // A name is another computer's word: nothing in it does anything.
    let names = |a: &mut App, two: &str| {
        let all = ["Ada".to_string(), two.to_string()];
        a.session.as_mut().unwrap().players.name_all(all);
        run(a, SECOND + 5);
    };
    let there = |a: &mut App| -> Vec<String> {
        rows(a)
            .into_iter()
            .filter(|r| !r.out && !r.bot)
            .map(|r| r.name)
            .collect()
    };
    for (two, called) in [
        ("{match.clock} | quit @!player, x\n", "match.clock qu"),
        ("", "Guest"),
        ("Player", "Guest"),
        ("ada", "ada 2"),
        ("Bob", "Bob"),
    ] {
        names(&mut a, two);
        assert_eq!(there(&mut a), ["Ada", called]);
    }

    // The menu is the host's; the guest reads what they wait for.
    assert!(seen(&mut a, 0, "Menu", "Host").is_some());
    assert_eq!(seen(&mut a, 1, "Menu", "Host"), None);
    assert_eq!(seen(&mut a, 0, "Status", "status"), None);
    assert_eq!(
        seen(&mut a, 1, "Status", "status").as_deref(),
        Some("Waiting for the host\nCourtyard   Deathmatch")
    );
    press(&mut a, "Host");
    turn(&mut a, "MODE", "More");
    assert_eq!(
        seen(&mut a, 1, "Status", "status").as_deref(),
        Some("Waiting for the host\nCourtyard   Team Deathmatch")
    );
    turn(&mut a, "MODE", "Less");
    let s = a.session.as_ref().unwrap();
    assert!(s.players[0].gui.holds_player() && !s.players[1].gui.holds_player());
    assert!(
        !s.escape_opens_gui(1),
        "the guest's Escape is Fio's own menu"
    );
    // Nor do their keys do anything to it.
    let guest = |a: &mut App, key: &'static str, down: bool| {
        a.session.as_mut().unwrap().queue_game_key(1, key, down);
        run(a, 3);
    };
    for key in ["R", "M", "V"] {
        guest(&mut a, key, true);
        guest(&mut a, key, false);
    }
    assert!(seen(&mut a, 0, "Menu", "Next").is_some());
    press(&mut a, "Next");
    assert_eq!(on_screen(&mut a, "Menu", "Other"), None);
    press(&mut a, "Play");
    run(&mut a, 5 * SECOND);
    assert_eq!(seen(&mut a, 0, "Menu", "Host"), None);
    notarget(&mut a);

    // Tab is for who holds it, and each finds their own line marked.
    assert_eq!(seen(&mut a, 1, "Board", "names"), None);
    guest(&mut a, "Tab", true);
    assert_eq!(seen(&mut a, 0, "Board", "names"), None);
    let lines = seen(&mut a, 1, "Board", "names").unwrap();
    let at = |lines: &str, who: &str| lines.split('\n').position(|l| l == who);
    assert_eq!(marked(&mut a, 1), at(&lines, "Bob"));
    assert_eq!(
        seen(&mut a, 1, "Board", "foot").as_deref(),
        Some("Esc: menu")
    );
    guest(&mut a, "Tab", false);
    assert_eq!(seen(&mut a, 1, "Board", "names"), None);

    // The guest dies: it is they who are told, and a click brings them back.
    let dead = |a: &App| [0, 1].map(|p| a.session.as_ref().unwrap().players[p].vitals.dead);
    let dies = |a: &mut App, who: &str, by: &str, place: usize| {
        for _ in 0..60 {
            if !dead(a)[place] {
                command(a, &format!("hurt {who} 900 by {by} with bullet"));
                frames(a, 6);
            }
        }
        assert!(dead(a)[place]);
        run(a, 3);
    };
    dies(&mut a, "!player2", "!player", 1);
    let s = a.session.as_ref().unwrap();
    assert!(s.players[1].deathcam && !s.players[0].deathcam && !a.watching.dying());
    let clock = |a: &mut App, p: usize| seen(a, p, "Clock", "leader").unwrap();
    assert_eq!(clock(&mut a, 0), "You lead with 1 of 3");
    assert!(clock(&mut a, 1).ends_with("Ada: 1 of 3") && clock(&mut a, 1).starts_with("You: "));
    run(&mut a, 5 * SECOND);
    assert!(dead(&a)[1], "until they click");
    guest(&mut a, "Mouse1", true);
    guest(&mut a, "Mouse1", false);
    run(&mut a, 5);
    assert!(!dead(&a)[1] && !a.session.as_ref().unwrap().players[1].deathcam);

    // The guest wins: each reads it their own way.
    for _ in 0..3 {
        dies(&mut a, "!player", "!player2", 0);
        assert!(
            a.session.as_ref().unwrap().players[0].deathcam
                || on_screen(&mut a, "Board", "title").is_some()
        );
        a.session
            .as_mut()
            .unwrap()
            .queue_game_key(0, "Mouse1", true);
        a.session
            .as_mut()
            .unwrap()
            .queue_game_key(0, "Mouse1", false);
        run(&mut a, 4 * SECOND);
    }
    let title = |a: &mut App, p: usize| seen(a, p, "Board", "title").unwrap();
    assert_eq!(
        [title(&mut a, 0), title(&mut a, 1)],
        ["Bob wins with 3", "You win with 3"]
    );
    let lines = seen(&mut a, 0, "Board", "names").unwrap();
    assert_eq!(
        [0, 1].map(|p| marked(&mut a, p)),
        ["Ada", "Bob"].map(|n| at(&lines, n))
    );
    assert!(!seen(&mut a, 1, "Board", "foot").unwrap().contains('R'));
    assert!(seen(&mut a, 0, "Board", "foot").unwrap().contains("with R"));

    // The guest is gone, and it is one's own game as ever.
    let none = std::iter::empty::<String>();
    a.session.as_mut().unwrap().players.name_all(none);
    command(&mut a, "ss");
    run(&mut a, SECOND + 5);
    assert_eq!(there(&mut a), ["You"]);
    assert_eq!(title(&mut a, 0), "Bob wins with 3");
    std::fs::remove_dir_all(dir).unwrap();
}

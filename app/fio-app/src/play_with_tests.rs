//! A map of one's own that says, or whose name says, what it is played with
//! (`play_with.rs`): the package `sdk/examples/multiplayer` as a person has
//! it, in the `packages` folder.

use std::path::{Path, PathBuf};

use crate::example_game_tests::{command, folder, run, said, state};
use crate::files_tests::one_package;
use crate::multiplayer_tests::{rows, set_to, whole};
use crate::play_with::{resolve, With, KEY};
use crate::{headless_app, App};
use egui::{pos2, vec2, Event, Modifiers, PointerButton, Rect};
use fio_editor::{Command, Editor};
use fio_json::Value;

/// A Fio with the package, which has `rules` changed, and these copies of
/// maps of Fio's: a name, and what it is a copy of.
fn fio(tag: &str, maps: &[(&str, &str)], rules: &[(&str, &str)]) -> PathBuf {
    let dir = folder(tag);
    let root = dir.join("mine");
    for d in ["maps", "packages", "navigation"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    let made = whole(&dir.join("made"), "courtyard", rules);
    std::fs::rename(made, root.join("packages/Multiplayer.fiopak")).unwrap();
    let from = fio_sim::assets::default_project_root();
    for (name, of) in maps {
        std::fs::copy(
            from.join(format!("maps/{of}.json")),
            root.join(format!("maps/{name}.json")),
        )
        .unwrap();
        let nav = from.join(format!("navigation/{of}.json"));
        if nav.is_file() {
            std::fs::copy(nav, root.join(format!("navigation/{name}.json"))).unwrap();
        }
    }
    root
}

fn open(root: &Path, map: &str) -> App {
    let registry = fio_editor::default_registry(Some(root));
    let ed = Editor::open(
        root.join(format!("maps/{map}.json")),
        registry,
        crate::new_context(),
    )
    .unwrap();
    let mut a = headless_app(ed, root.into());
    a.after_load();
    a.ui.nav.itself.when = crate::nav_itself::When::First;
    a
}

fn set(a: &mut App, setting: &str) {
    let row = fio_sim::session::pick_start(&a.ed.world).unwrap().row;
    let thing = a.ed.world.things.handle(row);
    a.edit_now(Command::SetThingProperty {
        thing,
        key: KEY.into(),
        value: Value::Str(setting.into()),
    });
}

/// What is played: the mode, the bots in it, and whether the menu is up.
fn played(a: &mut App) -> (String, usize, bool) {
    run(a, 5);
    let mode = state(a)
        .lines()
        .find_map(|l| l.strip_prefix("now\tmode "))
        .unwrap()
        .to_string();
    let bots = rows(a).iter().filter(|r| r.bot && !r.out).count();
    (mode, bots, set_to(a, "ARENA").is_some())
}

fn what(with: With) -> String {
    match with {
        With::Nothing => "nothing".into(),
        With::Automatic(None) => "automatic: alone".into(),
        With::Automatic(Some(m)) => format!("automatic: {}", m.setting()),
        With::Game(m) => m.setting(),
        With::Missing(t) => format!("missing: {t}"),
    }
}

/// Play, as the button and F5 have it, and what it began.
fn plays(a: &mut App) -> (String, usize, bool) {
    a.play_or_open();
    assert!(a.playing() && a.package.is_some(), "{}", a.ui.status);
    a.ui.nav.itself.when = crate::nav_itself::When::First;
    played(a)
}

fn free(bots: usize) -> (String, usize, bool) {
    ("free".into(), bots, false)
}

fn called(a: &App, name: &str) -> usize {
    let t = &a.ed.world.things;
    (0..t.len())
        .filter(|&r| t.props[r].get("name").and_then(Value::as_str) == Some(name))
        .count()
}

/// A setting by hand goes before the map's name, what it leaves out is as
/// usual there, and what cannot be is too.
#[test]
fn a_setting_or_a_name_says_what_a_map_is_played_with() {
    let _one = one_package();
    let root = fio("play-says", &[("DM_Tower", "Simple_Map_Test")], &[]);
    let mut a = open(&root, "DM_Tower");
    a.played_with(true);
    let page = a.play_with_page();
    assert!(page.auto && page.map == "DM_Tower" && page.offers.len() == 1);
    for (setting, map, comes_to) in [
        ("", "DM_Tower", "automatic: Multiplayer; mode free; bots 7"),
        ("", "ctf_hall", "automatic: Multiplayer; mode flags; bots 7"),
        (
            "",
            "CTF_Fortress_new",
            "automatic: Multiplayer; mode flying_flags; bots 7",
        ),
        ("", "Tower", "automatic: alone"),
        ("Nothing", "DM_Tower", "nothing"),
        ("Multiplayer", "Tower", "Multiplayer; mode free; bots 7"),
        (
            "multiplayer; bots 3",
            "CTF_Hall",
            "Multiplayer; mode flags; bots 3",
        ),
        (
            "Multiplayer; mode teams; bots 0",
            "DM_Tower",
            "Multiplayer; mode teams; bots 0",
        ),
        (
            "Multiplayer; mode chess; bots 99; menu yes",
            "DM_Tower",
            "Multiplayer; mode free; bots 7",
        ),
        ("Arena Wars; mode free", "DM_Tower", "missing: Arena Wars"),
    ] {
        assert_eq!(
            what(resolve(setting, map, &page.offers)),
            comes_to,
            "{setting:?} on {map}"
        );
    }
    let With::Automatic(Some(m)) = a.played_with(true) else {
        panic!()
    };
    assert_eq!(m.said(), "Multiplayer, Deathmatch, 7 bots");
    // One that is not saved yet has no name to go by.
    a.ed.path = None;
    assert_eq!(what(a.played_with(true)), "automatic: alone");
    // A package put there meanwhile, or taken away, is noticed.
    std::fs::remove_file(root.join("packages/Multiplayer.fiopak")).unwrap();
    a.played_with(true);
    assert!(a.play_with_page().offers.is_empty());
    std::fs::remove_dir_all(root.parent().unwrap()).unwrap();
}

/// Play is a match on the map as it is in the editor; what is saved in it is
/// loaded in it, it goes on to other arenas and back; and the editor is then
/// as it was, to the last undo step.
#[test]
fn a_match_is_played_on_the_unsaved_map_and_the_editor_comes_back_as_it_was() {
    let _one = one_package();
    let root = fio("play-unsaved", &[("DM_Tower", "Simple_Map_Test")], &[]);
    let file = root.join("maps/DM_Tower.json");
    let on_disk = std::fs::read(&file).unwrap();
    let mut a = open(&root, "DM_Tower");
    a.console_submit("spawn light");
    a.sim_home();
    let light =
        a.ed.world
            .things
            .of_kind(fio_world::Kind::Light)
            .last()
            .unwrap();
    a.edit_now(Command::Select(vec![fio_world::ObjectRef::Thing(
        a.ed.world.things.handle(light),
    )]));
    let light = a.ed.selection.clone();
    assert!(a.ed.is_modified() && light.len() == 1);
    a.cam.pos = [11.0, 22.0, 33.0];
    a.ui.views[0].center = [5.0, 6.0];
    a.ui.framed = [true; 3];
    let things = a.ed.world.things.len();
    let was = (
        fio_json::dumps_compact(&a.ed.level_data()),
        a.ed.undo_serial(),
        a.ed.path.clone(),
    );

    assert_eq!(plays(&mut a), free(7));
    assert_eq!(a.world_name(), "DM_Tower.json with kit");
    assert_eq!(a.ed.path, None, "nothing is saved over it");
    // The light is there: only the kit is more, but for its Player Start.
    let kit = 15;
    assert_eq!(a.ed.world.things.len(), things + kit);

    // Saved there, on to an arena, back by its name, and loaded.
    command(&mut a, "save there");
    command(&mut a, "map courtyard");
    assert_eq!(a.world_name(), "courtyard.json");
    command(&mut a, "map DM_Tower");
    assert_eq!(
        (a.world_name().as_str(), a.ed.world.things.len()),
        ("DM_Tower.json with kit", things + kit)
    );
    command(&mut a, "map courtyard");
    command(&mut a, "load there");
    assert_eq!(
        (a.world_name().as_str(), a.ed.world.things.len()),
        ("DM_Tower.json with kit", things + kit)
    );
    // Where nobody can start is not gone to.
    std::fs::write(
        root.join("maps/empty.json"),
        r#"{"version": 5, "brushes": [], "things": []}"#,
    )
    .unwrap();
    a.console_command("map empty with kit", false);
    assert!(
        a.playing() && a.world_name() == "DM_Tower.json with kit",
        "{}",
        a.ui.status
    );
    run(&mut a, 60);

    a.toggle_play();
    let back = |a: &App| {
        (
            fio_json::dumps_compact(&a.ed.level_data()),
            a.ed.undo_serial(),
            a.ed.path.clone(),
        )
    };
    assert!(!a.playing() && a.package.is_none() && a.own_match.parked.is_none());
    assert_eq!(back(&a), was);
    assert!(a.ed.is_modified() && a.ed.selection == light);
    assert_eq!(
        (a.cam.pos, a.ui.views[0].center, a.ui.framed),
        ([11.0, 22.0, 33.0], [5.0, 6.0], [true; 3])
    );
    assert_eq!(std::fs::read(&file).unwrap(), on_disk);
    a.edit_now(Command::Undo);
    assert_eq!(a.ed.world.things.len(), things - 1);
    a.edit_now(Command::Redo);
    assert_eq!(fio_json::dumps_compact(&a.ed.level_data()), was.0);

    // Out of a match in another arena it is this map that is come back to,
    // and Save saves it.
    assert_eq!(plays(&mut a), free(7));
    command(&mut a, "map courtyard");
    a.save();
    assert!(!a.playing() && a.package.is_none() && !a.ed.is_modified());
    let saved = String::from_utf8(std::fs::read(&file).unwrap()).unwrap();
    assert!(saved.contains("light") && !saved.contains("Rook"));

    // Opening another map asks about this one's changes, not the match's.
    a.console_submit("spawn light");
    a.sim_home();
    assert_eq!(plays(&mut a), free(7));
    a.guard_unsaved(crate::ui::Pending::New);
    assert!(!a.playing() && a.ed.path.as_deref() == Some(&*file));
    assert!(matches!(a.ui.dialog, crate::ui::Dialog::Unsaved(_)));
    std::fs::remove_dir_all(root.parent().unwrap()).unwrap();
}

/// The kind of match and the number of bots chosen by hand; no game at all;
/// one that is not here; and by itself, with the game beside it.
#[test]
fn what_is_set_by_hand_is_played() {
    let _one = one_package();
    let root = fio(
        "play-by-hand",
        &[
            ("Tower", "Simple_Map_Test"),
            ("CTF_Tower", "Simple_Map_Test"),
        ],
        &[],
    );
    let mut a = open(&root, "Tower");
    let alone = |a: &mut App| {
        a.play_or_open();
        assert!(a.playing() && a.package.is_none() && a.session.as_ref().unwrap().game.is_none());
        assert!(called(a, "Match") == 0);
        a.toggle_play();
    };
    alone(&mut a);
    set(&mut a, "Multiplayer; mode teams; bots 3");
    assert_eq!(plays(&mut a), ("teams".into(), 3, false));
    a.toggle_play();
    a.play_alone();
    assert!(a.playing() && a.package.is_none());
    a.toggle_play();
    set(&mut a, "nothing");
    alone(&mut a);
    set(&mut a, "Arena Wars; mode free");
    assert_eq!(said(&a, "Arena Wars"), 0);
    alone(&mut a);
    assert_eq!(
        said(
            &a,
            "'Arena Wars' is not in the packages folder: this map is played by itself"
        ),
        1
    );
    // A script's Play is the map's own, whatever it is called.
    let mut a = open(&root, "CTF_Tower");
    a.toggle_play();
    assert!(a.playing() && a.package.is_none());
    a.toggle_play();
    // Without flags it is played as the game plays such a map.
    assert_eq!(plays(&mut a), ("teams".into(), 7, false));
    std::fs::remove_dir_all(root.parent().unwrap()).unwrap();
}

/// DM_Overgrown, and Fio's maps that are arenas of the package too: the
/// file's own, at once, with their bots, starts and flags.
#[test]
fn fios_own_arenas_are_played_from_the_editor() {
    let _one = one_package();
    let all = [
        ("DM_Overgrown", "free"),
        ("DM_Fan", "free"),
        ("DM_Retro", "free"),
        ("CTF_Tunnel", "flags"),
        ("CTF_Hexagon", "flags"),
    ];
    let root = fio(
        "play-arenas",
        &all.map(|(m, _)| (m, m)),
        &[("countdown", "0")],
    );
    for (map, mode) in all {
        let mut a = open(&root, map);
        a.console_submit("spawn light");
        a.sim_home();
        let count = |a: &App| {
            (
                a.ed.world.brushes.len(),
                a.ed.world.things.of_kind(fio_world::Kind::Light).count(),
            )
        };
        let was = count(&a);
        assert_eq!(plays(&mut a), (mode.into(), 7, false), "{map}");
        assert_eq!(count(&a).1, was.1, "{map}: the one in the editor");
        assert_eq!(a.world_name(), format!("{map}.json with kit"));
        for name in ["Match", "Red knows", "Rook"] {
            assert_eq!(called(&a, name), 1, "{map}: {name}");
        }
        for _ in 0..20 * 60 {
            run(&mut a, 1);
            a.nav_itself_see();
        }
        let at: Vec<[f64; 3]> = rows(&mut a)
            .iter()
            .filter(|r| r.bot && !r.out)
            .map(|r| r.at)
            .collect();
        let starts = &a.ed.world.things;
        let start = |p: &[f64; 3]| {
            starts
                .of_kind(fio_world::Kind::PlayerStart)
                .any(|r| starts.pos[r].distance((*p).into()) < 60.0)
        };
        assert!(
            at.iter().filter(|p| !start(p)).count() >= 4,
            "{map}: they stand about: {at:?}"
        );
        assert!(
            a.session.as_ref().unwrap().game.as_ref().unwrap().running(),
            "{map}: {}",
            a.ui.status
        );
        a.toggle_play();
        assert_eq!(count(&a), was, "{map}");
        assert!(a.ed.is_modified() && a.package.is_none());
    }
    std::fs::remove_dir_all(root.parent().unwrap()).unwrap();
}

/// The rows of the setting, drawn, clicked, and what the click made of it.
struct Form {
    ctx: egui::Context,
    page: crate::play_with::Page,
    said: String,
    time: f64,
}

impl Form {
    fn frame(&mut self, events: Vec<Event>) -> Vec<(String, Rect)> {
        self.time += 0.02;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 700.0));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let (page, said) = (self.page.clone(), self.said.clone());
        let mut to = None;
        let mut out = self.ctx.run_ui(input, |ui| {
            egui::Grid::new("form").num_columns(2).show(ui, |ui| {
                to = to.take().or(crate::play_with::rows(ui, true, &said, &page))
            });
        });
        out.textures_delta.clear();
        if let Some(to) = to {
            self.said = to;
        }
        fn texts(shape: &egui::Shape, all: &mut Vec<(String, Rect)>) {
            match shape {
                egui::Shape::Text(t) => {
                    all.push((t.galley.text().into(), t.visual_bounding_rect()))
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, all)),
                _ => {}
            }
        }
        let mut all = Vec::new();
        out.shapes.iter().for_each(|s| texts(&s.shape, &mut all));
        all
    }

    fn click(&mut self, text: &str) {
        let shown = self.frame(vec![]);
        // (The last is in front: the list, once it is open.)
        let at = shown
            .iter()
            .rev()
            .find(|(t, _)| t == text)
            .unwrap_or_else(|| panic!("no {text} in {shown:?}"))
            .1
            .center();
        self.frame(vec![Event::PointerMoved(at)]);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            }]);
        }
        self.frame(vec![]);
        self.frame(vec![]);
    }

    fn shows(&mut self, text: &str) -> bool {
        self.frame(vec![]).iter().any(|(t, _)| t == text)
    }
}

/// The lists are the packages' own: which there are, and what each lets one
/// choose.
#[test]
fn the_form_offers_what_the_packages_say() {
    let _one = one_package();
    let root = fio("play-form", &[("DM_Tower", "Simple_Map_Test")], &[]);
    let mut a = open(&root, "DM_Tower");
    a.played_with(true);
    let ctx = egui::Context::default();
    crate::qt::install_fonts(&ctx, &fio_sim::assets::default_project_root(), 9.0);
    let mut f = Form {
        ctx,
        page: a.play_with_page(),
        said: String::new(),
        time: 0.0,
    };
    f.frame(vec![]);
    let automatic = "Automatic: Multiplayer, Deathmatch, 7 bots";
    assert!(
        f.shows(automatic) && f.shows("Match:") && f.shows("Bots:"),
        "{:?}",
        f.frame(vec![])
    );
    f.click("Deathmatch");
    f.click("Capture the Flag");
    assert_eq!(f.said, "Multiplayer; mode flags; bots 7");
    f.click("7");
    f.click("3");
    assert_eq!(f.said, "Multiplayer; mode flags; bots 3");
    f.click("Multiplayer");
    f.click("Nothing, just this map");
    assert_eq!(f.said, "nothing");
    assert!(!f.shows("Bots:"));
    f.click("Nothing, just this map");
    f.click(automatic);
    assert_eq!(f.said, "");
    // It says when the game is not there, and lets it be.
    f.said = "Arena Wars; mode free".into();
    assert!(f.shows("Arena Wars (not in the packages folder)") && f.said.starts_with("Arena Wars"));
    std::fs::remove_dir_all(root.parent().unwrap()).unwrap();
}

/// Multiplayer's own menu in the 2D views comes from its package, on a map that
/// is played in it: flags and spawns, with pictures that are there. (Nothing of
/// it is in Fio.)
#[test]
fn the_package_brings_its_own_menu() {
    let _one = one_package();
    let root = fio(
        "play-menu",
        &[
            ("DM_Tower", "Simple_Map_Test"),
            ("Plain", "Simple_Map_Test"),
        ],
        &[],
    );
    let mut a = open(&root, "Plain");
    a.see_own_match();
    assert!(a.own_match.shown.is_none(), "no menu of a game's here");
    let mut a = open(&root, "DM_Tower");
    a.see_own_match();
    let game = a.own_match.shown.as_ref().unwrap().offer.clone();
    let rows: Vec<_> = game.places.iter().map(|p| p.label.as_str()).collect();
    let all = ["Orange Flag", "Green Flag", "Orange spawn", "Green spawn"];
    assert_eq!(
        (game.title().as_str(), &rows[..]),
        ("Multiplayer", &all[..])
    );
    for what in game.places.iter().cloned() {
        a.edit_now(Command::PlaceReady {
            what: Box::new(what),
            view: fio_editor::ViewKind::Top,
            at: [0.0, 0.0],
            under: 1000.0,
        });
        a.sim_home();
    }
    let things = &a.ed.world.things;
    for name in all.map(|n| n.replace("Flag", "flag")) {
        assert_eq!(things.named(&name).len(), 1, "{name}");
    }
    let flag = &things.props[things.named("Green flag")[0]];
    let picture = flag.get("sprite_path").and_then(Value::as_str).unwrap();
    let game = "../../sdk/examples/multiplayer";
    let picture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(game)
        .join(picture);
    assert!(picture.is_file(), "{picture:?}");
    std::fs::remove_dir_all(root).unwrap();
}

/// Whoever begins to play is heard once, in Fio alone and in a match; there
/// it is the match that says when, and in which colour.
#[test]
fn the_first_player_is_heard_to_arrive_once() {
    let _one = one_package();
    let maps = [
        ("Tower", "Simple_Map_Test"),
        ("CTF_Tower", "Simple_Map_Test"),
    ];
    let root = fio("play-heard", &maps, &[]);
    for (map, team) in [("Tower", false), ("CTF_Tower", true)] {
        let mut a = open(&root, map);
        if !team {
            a.toggle_play();
        } else {
            plays(&mut a);
        }
        let (mut heard, mut came) = (Vec::new(), Vec::new());
        for _ in 0..60 {
            run(&mut a, 1);
            let s = a.session.as_mut().unwrap();
            s.drain_sounds(&mut heard);
            let me = fio_sim::combat::Comer::Player(s.players[0].id);
            let of_me = s.gunfire.arrivals.iter().filter(|x| x.who == me);
            came.extend(of_me.map(|x| (x.at, x.tint)));
        }
        let at = came[0].0;
        came.dedup();
        assert_eq!(came.len(), 1, "{map}: {came:?}");
        let mine = |r: &&fio_sim::sounds::SoundRequest| match r {
            fio_sim::sounds::SoundRequest::Play(p) => {
                let near = |q: [f64; 3]| (q[0] - at[0]).abs() < 2.0 && (q[2] - at[2]).abs() < 2.0;
                p.file.ends_with("spawn.mp3") && p.position.is_some_and(near)
            }
            _ => false,
        };
        assert_eq!(heard.iter().filter(mine).count(), 1, "{map}: {heard:?}");
        let colours = [[255, 125, 8], [164, 172, 72]];
        assert_eq!(colours.contains(&came[0].1), team, "{map}: {came:?}");
        a.toggle_play();
    }
    std::fs::remove_dir_all(root.parent().unwrap()).unwrap();
}

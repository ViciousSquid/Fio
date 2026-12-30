//! Machines of one network, window-less, with maps of their own.

use super::*;
use crate::example_game_tests::{command, folder};
use crate::headless_app;
use fio_editor::Command;
use std::time::{Duration, Instant};

const MAP: &str = r#"{"version": 5, "brushes": [
  {"id": "7d444840-9dc0-41d1-b245-5ffdce74fad2", "name": "floor", "pos": [0, -8, 0], "size": [512, 16, 512]}], "things": [
  {"type": "playerstart", "pos": [0, 40, 0], "properties": {"type": "playerstart", "name": "start", "primary": true}}]}"#;

pub(crate) struct Desk {
    // (Several of them are more than a test's stack holds.)
    pub app: Box<App>,
    pub root: PathBuf,
    /// Its frames take the time they take, as on a screen: when the last was.
    /// None: each is a tick's, as fast as it goes.
    pub real: Option<Instant>,
}

impl Desk {
    /// Somebody called `name`, with these maps, the first of them open.
    pub fn new(tag: &str, name: &str, maps: &[(&str, &str)]) -> Desk {
        let root = folder(&format!("{tag}-{name}"));
        std::fs::create_dir_all(root.join("maps")).unwrap();
        for (map, text) in maps {
            std::fs::write(root.join(format!("maps/{map}.json")), text).unwrap();
        }
        std::fs::write(
            root.join("settings.ini"),
            format!("[Network]\nname = {name}\n"),
        )
        .unwrap();
        let shipped = fio_sim::assets::default_project_root();
        let first = root.join(format!("maps/{}.json", maps[0].0));
        let registry = fio_editor::default_registry(Some(&shipped));
        let ed = Editor::open(first, registry, crate::new_context()).unwrap();
        let mut app = headless_app(ed, root.clone());
        app.after_load();
        Desk {
            app: Box::new(app),
            root,
            real: None,
        }
    }

    pub fn said(&self, what: &str) -> bool {
        crate::example_game_tests::said(&self.app, what) > 0
    }

    /// One change of the map, which is not saved.
    pub fn change(&mut self) {
        let floor = fio_world::ObjectRef::Brush(self.app.ed.world.brushes.handle(0));
        self.app.edit_now(Command::Select(vec![floor]));
        self.app.edit_now(Command::Nudge {
            view: fio_editor::grid::ViewKind::Top,
            arrow: fio_editor::Arrow::Right,
            shift: false,
        });
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub(crate) fn until(what: &str, all: &mut [&mut Desk], done: impl Fn(&[&mut Desk]) -> bool) {
    let end = Instant::now() + Duration::from_secs(30);
    while !done(all) {
        assert!(
            Instant::now() < end,
            "{what}: {:?}",
            all.iter().map(|d| &d.app.ui.status).collect::<Vec<_>>()
        );
        std::thread::sleep(Duration::from_millis(3));
        all.iter_mut().for_each(|d| d.app.net_frame());
    }
}

pub(crate) fn host(desk: &mut Desk) -> u16 {
    desk.app.toggle_networking();
    desk.app.net_act(Do::Host {
        internet: false,
        router: false,
        port: None,
    });
    until("it hosts", &mut [&mut *desk], |d| {
        d[0].app.net_stage() == Stage::Host
    });
    desk.app.net.net.as_ref().unwrap().shown().port
}

pub(crate) fn join(desk: &mut Desk, port: u16) {
    desk.app.toggle_networking();
    desk.app.net_act(Do::Join(
        fio_net::code::read(&format!("127.0.0.1:{port}")).unwrap(),
    ));
    let knocks = |d: &[&mut Desk]| d[0].app.net_stage() != Stage::Looking;
    until("it knocks", &mut [desk], knocks);
}

/// Another way of writing the same map is the same map, and saving it is no
/// change; another place of one brush is one.
#[test]
fn a_mark_is_of_what_is_in_a_map() {
    let shipped = fio_sim::assets::default_project_root();
    let of = |text: &str| mark_of(fio_json::parse(text).unwrap(), &shipped).unwrap();
    let mark = of(MAP);
    assert_eq!(mark.len(), 64);
    let other = r#"{"created": "2020-01-01", "things": [
        {"properties": {"primary": true, "name": "start", "type": "playerstart"}, "pos": [0.0, 40.0, 0.0], "type": "playerstart"}],
        "brushes": [{"size": [512, 16.0, 512], "pos": [0, -8, 0], "name": "floor", "id": "7d444840-9dc0-41d1-b245-5ffdce74fad2"}],
        "version": 5}"#;
    assert_eq!(of(other), mark);
    // Without ids it has others each time it is opened, and is the same.
    let id = "\"id\": \"7d444840-9dc0-41d1-b245-5ffdce74fad2\",";
    assert_eq!(of(&MAP.replace(id, "")), mark);
    assert_ne!(of(&MAP.replace("[0, -8, 0]", "[0, -8, 1]")), mark);
    assert_ne!(of(&MAP.replace("\"start\"", "\"Start\"")), mark);

    // Fio's own maps: opened, saved, opened again.
    let dir = folder("marks");
    std::fs::create_dir_all(&dir).unwrap();
    let kept = Kept::default();
    for map in [
        "Simple_Map_Test",
        "Terrain_Stacked_Test",
        "Receptacle_Test",
        "physics_test",
        "MonsterTest",
        "DM_Retro",
        "DM_Overgrown",
    ] {
        let file = shipped.join(format!("maps/{map}.json"));
        let was = mark_of_file(&file, &shipped, &kept).unwrap();
        let registry = fio_editor::default_registry(Some(&shipped));
        let mut ed = Editor::open(&file, registry, crate::new_context()).unwrap();
        assert_eq!(
            mark_of(ed.level_data(), &shipped).unwrap(),
            was,
            "{map} as it is in the editor"
        );
        let copy = dir.join(format!("{map}.json"));
        ed.save_as(&copy).unwrap();
        assert_eq!(
            mark_of_file(&copy, &shipped, &kept).unwrap(),
            was,
            "{map} saved again"
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

/// Only who has the host's map comes in: the map as it is in the host's
/// editor, saved or not.
#[test]
fn who_has_another_version_of_the_map_is_refused() {
    let moved = MAP.replace("[0, -8, 0]", "[0, -9, 0]");
    let mut ada = Desk::new("same", "Ada", &[("DM_Overgrown", MAP)]);
    // (Written otherwise, and not the map that is open.)
    let spaced = MAP.replace(": ", " :\n ");
    let mut ben = Desk::new("same", "Ben", &[("hall", MAP), ("DM_Overgrown", &spaced)]);
    let mut cleo = Desk::new("same", "Cleo", &[("DM_Overgrown", &moved)]);
    let mut dan = Desk::new("same", "Dan", &[("hall", MAP)]);
    let port = host(&mut ada);
    join(&mut ben, port);
    until("Ben is in", &mut [&mut ada, &mut ben], |d| {
        d[1].app.net_stage() == Stage::Joined && d[0].said("Ben is here")
    });
    for (who, theirs, ours) in [
        (
            &mut cleo,
            "Your copy of 'DM_Overgrown' differs from the Host's and was refused",
            "Cleo's copy of 'DM_Overgrown' differs from yours and was refused",
        ),
        (
            &mut dan,
            "You do not have 'DM_Overgrown', which the Host is playing",
            "Dan does not have 'DM_Overgrown', which you are playing, and was refused",
        ),
    ] {
        join(who, port);
        until(theirs, &mut [&mut ada, who], |d| {
            d[1].said(theirs) && d[0].said(ours)
        });
        assert_eq!(who.app.net_stage(), Stage::Off);
        assert_eq!(who.app.net.shown.trouble, theirs);
    }
    // A change that is not saved is one; what is undone is none.
    ada.change();
    ben.app.net_act(Do::Leave);
    join(&mut ben, port);
    let theirs = "Your copy of 'DM_Overgrown' differs from the Host's and was refused";
    until("Ben has the old one", &mut [&mut ada, &mut ben], |d| {
        d[1].said(theirs)
    });
    ada.app.edit_now(Command::Undo);
    join(&mut ben, port);
    until("Ben is in again", &mut [&mut ada, &mut ben], |d| {
        d[1].app.net_stage() == Stage::Joined
    });
    for d in [ada, ben, cleo, dan] {
        std::fs::remove_dir_all(&d.root).unwrap();
    }
}

/// Hosting begins while a map is played whose changes are in no file: it
/// cannot be compared, and the host is told what to do.
#[test]
fn a_map_changed_and_in_play_is_compared_once_play_has_stopped() {
    let mut ada = Desk::new("unsaved", "Ada", &[("hall", MAP)]);
    let mut ben = Desk::new("unsaved", "Ben", &[("hall", MAP)]);
    ada.change();
    ada.app.play_or_open();
    let port = host(&mut ada);
    join(&mut ben, port);
    until("nobody comes in", &mut [&mut ada, &mut ben], |d| {
        d[0].said("Ben was refused: stop Play once") && d[1].said("The Host has to stop Play once")
    });
    ada.app.toggle_play();
    join(&mut ben, port);
    let theirs = "Your copy of 'hall' differs from the Host's and was refused";
    until(theirs, &mut [&mut ada, &mut ben], |d| d[1].said(theirs));
    // Begun while hosting, the map is marked before Play changes it.
    ada.app.save();
    std::fs::copy(
        ada.root.join("maps/hall.json"),
        ben.root.join("maps/hall.json"),
    )
    .unwrap();
    ada.app.ed.mark_unsaved();
    ada.app.play_or_open();
    assert!(ada.app.playing());
    join(&mut ben, port);
    until("Ben is in", &mut [&mut ada, &mut ben], |d| {
        d[1].app.net_stage() == Stage::Joined
    });
    for d in [ada, ben] {
        std::fs::remove_dir_all(&d.root).unwrap();
    }
}

/// The host's Play waits until all who are in have the same map, and does not
/// begin where one has not. So does going to another map in Play.
#[test]
fn play_begins_when_all_have_the_same_map() {
    let other = MAP.replace("floor", "ground");
    let mut ada = Desk::new(
        "begins",
        "Ada",
        &[("one", MAP), ("two", MAP), ("three", MAP), ("four", MAP)],
    );
    let mut ben = Desk::new(
        "begins",
        "Ben",
        &[("one", MAP), ("two", MAP), ("three", &other)],
    );
    let port = host(&mut ada);
    join(&mut ben, port);
    until("Ben is in", &mut [&mut ada, &mut ben], |d| {
        d[0].said("Ben is here")
    });
    ada.app.play_or_open();
    assert!(!ada.app.playing(), "Ben is asked first");
    until("Play", &mut [&mut ada, &mut ben], |d| d[0].app.playing());

    command(&mut ada.app, "map two");
    until("two", &mut [&mut ada, &mut ben], |d| {
        d[0].app.ed.path.as_ref().unwrap().ends_with("two.json")
    });
    assert!(ada.app.playing());
    for (map, theirs, ours) in [
        (
            "three",
            "Your copy of 'three' differs from the Host's and was refused",
            "Ben's copy of 'three' differs from yours and was refused",
        ),
        (
            "four",
            "You do not have 'four', which the Host is playing",
            "Ben does not have 'four', which you are playing, and was refused",
        ),
    ] {
        command(&mut ada.app, &format!("map {map}"));
        until(ours, &mut [&mut ada, &mut ben], |d| {
            d[0].said(ours) && d[1].said(theirs) && d[0].app.net.same.go.is_none()
        });
        assert!(ada.app.playing() && ada.app.ed.path.as_ref().unwrap().ends_with("two.json"));
        assert_eq!(ben.app.net_stage(), Stage::Joined, "still in");
    }
    // Ben gets the file: it goes on.
    std::fs::write(ben.root.join("maps/three.json"), MAP).unwrap();
    command(&mut ada.app, "map three");
    until("three", &mut [&mut ada, &mut ben], |d| {
        d[0].app.ed.path.as_ref().unwrap().ends_with("three.json")
    });

    // A change nobody else has: no Play, until Ben is gone.
    ada.app.toggle_play();
    ada.change();
    ada.app.play_or_open();
    until("no Play", &mut [&mut ada, &mut ben], |d| {
        d[0].said("everybody must have the same map") && d[0].app.net.same.go.is_none()
    });
    assert!(!ada.app.playing());
    ada.app.play_or_open();
    ben.app.net_act(Do::Leave);
    until("alone again", &mut [&mut ada, &mut ben], |d| {
        d[0].said("Ben has left")
    });
    if !ada.app.playing() {
        ada.app.play_or_open();
    }
    assert!(ada.app.playing());
    for d in [ada, ben] {
        std::fs::remove_dir_all(&d.root).unwrap();
    }
}

/// A match on one's own map in a package's game: both must be the same.
#[test]
fn a_match_needs_the_same_package_too() {
    use crate::files_tests::one_package;
    let _one = one_package();
    let made = crate::multiplayer_tests::whole(&folder("same-made"), "courtyard", &[]);
    let give = |d: &Desk, more: &[u8]| {
        std::fs::create_dir_all(d.root.join("packages")).unwrap();
        let mut bytes = std::fs::read(&made).unwrap();
        bytes.extend(more);
        std::fs::write(d.root.join("packages/Multiplayer.fiopak"), bytes).unwrap();
    };
    let mut ada = Desk::new("package", "Ada", &[("DM_Hall", MAP)]);
    let mut ben = Desk::new("package", "Ben", &[("DM_Hall", MAP)]);
    give(&ada, b"");
    let port = host(&mut ada);
    join(&mut ben, port);
    until("Ben is in", &mut [&mut ada, &mut ben], |d| {
        d[0].said("Ben is here")
    });
    // Ben's is missing, then another, then the same.
    let none = "You do not have 'Multiplayer', which the Host is playing";
    ada.app.play_or_open();
    until(none, &mut [&mut ada, &mut ben], |d| {
        d[1].said(none) && d[0].app.net.same.go.is_none()
    });
    // (A zip may have something after its end.)
    give(&ben, b" ");
    let differs = "Your copy of 'Multiplayer' differs from the Host's and was refused";
    ada.app.play_or_open();
    until(differs, &mut [&mut ada, &mut ben], |d| {
        d[1].said(differs) && d[0].app.net.same.go.is_none()
    });
    assert!(!ada.app.playing());
    give(&ben, b"");
    ada.app.play_or_open();
    until("the match", &mut [&mut ada, &mut ben], |d| {
        d[0].app.playing()
    });
    assert_eq!(ada.app.world_name(), "DM_Hall.json with kit");
    // On to one of the package's own, which is the same there.
    command(&mut ada.app, "map courtyard");
    until("courtyard", &mut [&mut ada, &mut ben], |d| {
        d[0].app.world_name() == "courtyard.json"
    });
    std::fs::remove_dir_all(made.parent().unwrap()).unwrap();
    for d in [ada, ben] {
        std::fs::remove_dir_all(&d.root).unwrap();
    }
}

/// What another machine calls a map is a name, and never a way anywhere.
#[test]
fn a_name_from_outside_leads_nowhere() {
    let d = Desk::new("names", "Ada", &[("hall", MAP)]);
    std::fs::write(d.root.join("outside.json"), MAP).unwrap();
    assert_eq!(
        d.app.maps_called("hall"),
        [d.root.join("maps/hall.json"), d.root.join("maps/hall.json")]
    );
    for name in [
        "../outside",
        "..",
        ".",
        "",
        "/etc/passwd",
        "a/../hall",
        "..\\outside",
        "C:\\hall",
        "hall\0",
        "hall.json",
    ] {
        assert!(d.app.maps_called(name).is_empty(), "{name:?}");
    }
    std::fs::remove_dir_all(&d.root).unwrap();
}

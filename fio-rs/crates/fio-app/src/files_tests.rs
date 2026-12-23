//! Saving before what waits on it, and game packages exported and played
//! (`files_ui.rs`, `packages_ui.rs`).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::files_ui::FileFor;
use crate::loading::Source;
use crate::ui::{Dialog, Pending};
use crate::{headless_app, App};
use fio_editor::Editor;
use fio_sim::io_host::LevelChange;

const START: &str = r#"{"brushes": [{"id": "floor", "name": "floor", "pos": [0, -32, 0], "size": [2048, 64, 2048], "textures": {"top": "only.png"}}],
  "things": [{"type": "playerstart", "pos": [0, 40, 0], "properties": {"name": "start", "id": "s"}},
             {"type": "level_changer", "pos": [500, 40, 0], "properties": {"type": "level_changer", "name": "on", "id": "c", "target_map": "maps/next.json"}}]}"#;
const NEXT: &str = r#"{"brushes": [], "things": [{"type": "playerstart", "pos": [100, 40, 0], "properties": {"name": "front", "id": "s1"}}]}"#;

fn app(tag: &str) -> (App, PathBuf) {
    let dir = std::env::temp_dir().join(format!("fio-files-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("maps")).unwrap();
    std::fs::create_dir_all(dir.join("assets/textures")).unwrap();
    std::fs::write(dir.join("maps/start.json"), START).unwrap();
    std::fs::write(dir.join("maps/next.json"), NEXT).unwrap();
    std::fs::write(dir.join("assets/textures/only.png"), "only").unwrap();
    let ed = Editor::open(dir.join("maps/start.json"), fio_editor::default_registry(None), crate::new_context()).unwrap();
    (headless_app(ed, dir.clone()), dir)
}

#[test]
fn an_untitled_map_is_saved_before_the_next_is_opened() {
    let (mut a, dir) = app("save");
    let next = Source::File(dir.join("maps/next.json"));
    a.console_submit("spawn light");
    a.ed.path = None;
    a.save_then(Some(Pending::Open(next)));
    // Where to is asked first; the open map stays until then.
    let Dialog::File(_, then) = std::mem::replace(&mut a.ui.dialog, Dialog::None) else { panic!("no dialog") };
    assert!(matches!(then, FileFor::SaveMap(Some(_))));
    a.file_chosen(dir.join("maps/mine.json"), 0, then);
    assert!(std::fs::read_to_string(dir.join("maps/mine.json")).unwrap().contains("light"));
    assert!(a.ed.path.as_ref().unwrap().ends_with("maps/next.json"));

    // One that cannot be written loses nothing.
    a.console_submit("spawn light");
    a.file_chosen(dir.join("no/such/folder/x.json"), 0, FileFor::SaveMap(Some(Pending::New)));
    assert!(a.ed.is_modified() && a.ed.path.as_ref().unwrap().ends_with("maps/next.json"));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The package played is one for the whole program (`asset_archive`): tests
/// that play one hold this meanwhile.
pub(crate) fn one_package() -> std::sync::MutexGuard<'static, ()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    ONE.lock().unwrap_or_else(|e| e.into_inner())
}

#[test]
fn a_package_is_exported_and_played_without_the_project() {
    let _one = one_package();
    let (mut a, dir) = app("package");
    // The map as it is now, not as it was saved.
    a.console_submit("spawn light");
    for map in ["start", "next"] {
        fio_nav::save(&dir, map, &fio_nav::Navigation { ignored: vec![map.into()], ..Default::default() }).unwrap();
    }
    let file = dir.join("game.fiopak");
    a.export_package(file.clone());
    let ctx = egui::Context::default();
    let since = Instant::now();
    while a.ui.export.exporting() {
        assert!(since.elapsed() < Duration::from_secs(60));
        std::thread::sleep(Duration::from_millis(5));
        a.poll_export(&ctx);
    }
    assert!(file.is_file(), "{}", a.ui.status);
    assert!(a.ed.is_modified(), "the map itself was not saved");

    let away = dir.join("away");
    std::fs::create_dir_all(away.join("maps")).unwrap();
    let ed = Editor::new_map(fio_editor::default_registry(None), crate::new_context()).unwrap();
    let mut b = headless_app(ed, away.clone());
    b.play_package(&file);
    let count = |a: &App| a.ed.world.things.len();
    assert_eq!((b.ed.path.is_none(), count(&b)), (true, 3), "{}", b.ui.status);
    // Its maps have no path, and their navigation all the same.
    let goes_by = |a: &App| a.ed.navigation.as_ref().map(|n| n.ignored[0].clone());
    assert_eq!(goes_by(&b).as_deref(), Some("start"));
    let bytes = |rel: &str| fio_sim::assets::Assets::new(&away).bytes(rel);
    assert_eq!(bytes("assets/textures/only.png").as_deref(), Some(&b"only"[..]));

    // On to its next level, which is in it as well.
    b.toggle_play();
    b.follow_level_change(LevelChange {
        target_map: Some("maps/next.json".into()),
        destination_spawn: String::new(),
        generate: false,
        generator_params: None,
    });
    assert!(b.session.is_some() && count(&b) == 1, "{}", b.ui.status);
    assert_eq!(goes_by(&b).as_deref(), Some("next"));
    b.toggle_play();
    // A map of one's own ends it.
    std::fs::write(away.join("maps/own.json"), NEXT).unwrap();
    b.file_chosen(away.join("maps/own.json"), 0, FileFor::OpenMap);
    assert!(b.package.is_none() && bytes("assets/textures/only.png").is_none());
    assert_eq!(goes_by(&b), None);

    // Tools > Play Game Package and the asset browser's list end the same.
    let mut opened = Vec::new();
    for by_menu in [true, false] {
        b.proceed(Pending::New);
        assert!(b.package.is_none());
        if by_menu {
            b.file_chosen(file.clone(), 0, FileFor::PlayPackage);
        } else {
            b.guard_unsaved(Pending::Package(file.clone()));
        }
        assert!(b.package.is_some());
        opened.push((b.ed.world.to_level(), b.ui.status.clone(), b.playing(), bytes("assets/textures/only.png")));
    }
    assert!(opened[0] == opened[1]);
    b.file_chosen(away.join("maps/own.json"), 0, FileFor::OpenMap);
    // Settings say whether it opens in the editor or as the game alone.
    b.ui.settings.path = away.join("settings.ini");
    for (set, stays) in [("True", true), ("False", false)] {
        std::fs::write(&b.ui.settings.path, format!("[Kiosk]\nlaunch_in_editor = {set}\n")).unwrap();
        assert_eq!(b.packages_open_in_editor(), stays);
    }

    // What is no package leaves the open map alone.
    b.play_package(&away.join("maps/own.json"));
    assert!(b.package.is_none() && b.ed.path.as_ref().unwrap().ends_with("maps/own.json"));
    assert!(b.ui.status.starts_with("Failed to load game package"), "{}", b.ui.status);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn play_with_no_map_asks_which_to_open() {
    let (mut a, dir) = app("play-open");
    a.proceed(Pending::New);
    assert!(a.nothing_open());
    a.play_or_open();
    let Dialog::File(_, then) = std::mem::replace(&mut a.ui.dialog, Dialog::None) else { panic!("no dialog") };
    assert!(matches!(then, FileFor::OpenMap) && !a.playing());
    // Something made: Play is Play, and says what is missing.
    a.console_submit("spawn light");
    a.play_or_open();
    assert!(matches!(a.ui.dialog, Dialog::None) && !a.nothing_open());
    assert!(a.ui.status.starts_with("No PlayerStart"), "{}", a.ui.status);
    std::fs::remove_dir_all(&dir).unwrap();
}

fn to_next() -> LevelChange {
    LevelChange { target_map: Some("maps/next.json".into()), destination_spawn: String::new(), generate: false, generator_params: None }
}

/// A pack with a map in it, as `assets/theme_1970s.fiopak` is: its map is
/// one of the project's while the pack is there, and only then.
#[test]
fn a_theme_packs_maps_come_and_go_with_it() {
    let (mut a, dir) = app("theme");
    let maps = dir.join("maps");
    // `next` is in the pack alone, with a texture `start` uses.
    std::fs::remove_file(maps.join("next.json")).unwrap();
    std::fs::remove_file(dir.join("assets/textures/only.png")).unwrap();
    let pack = dir.join("assets/theme_test.fiopak");
    let zip = fio_format::zip::build(&[("maps/next.json", NEXT.as_bytes(), 8), ("assets/textures/only.png", b"only", 0), ("assets/textures/old/wall.png", b"wall", 0)]).unwrap();
    std::fs::write(&pack, zip).unwrap();
    let listed = || fio_app::asset_browser::maps_list(&dir.join("maps"));
    assert_eq!(listed(), ["next.json", "start.json"]);
    assert_eq!(fio_app::asset_index::AssetIndex::scan(&dir).archive_name("assets/textures/only.png"), Some("theme_test.fiopak"));
    assert_eq!(fio_app::forms::start_names(&dir, "next"), ["front"]);
    // The folder panel has the pack, its folders under it; unticked, none
    // of its files are listed.
    use fio_app::asset_browser as ab;
    let index = fio_app::asset_index::AssetIndex::scan(&dir);
    let tree = ab::folder_tree(&index, "assets/textures", &[".png"], true);
    assert_eq!(tree.iter().map(|n| (n.name.as_str(), n.held, n.children[0].name.as_str())).collect::<Vec<_>>(), [("theme_test", 2, "old")]);
    let spec = ab::Spec::new(ab::TabKind::Textures);
    std::fs::write(dir.join("assets/textures/loose.png"), "loose").unwrap();
    let index = fio_app::asset_index::AssetIndex::scan(&dir);
    let names = |folder: &str, pack, ini| {
        let mut items = ab::list(&index, &spec, folder, pack, false, ab::Filters::ALL);
        ab::mark_packs(&index, &mut items);
        ab::without_packs(&mut items, pack, &ab::hidden_packs(ini));
        items.into_iter().map(|i| (i.name, i.pack.is_some())).collect::<Vec<_>>()
    };
    let item = |n: &str, packed| (n.to_string(), packed);
    let pack_name = Some("theme_test.fiopak");
    assert_eq!(names("assets/textures", None, ""), [item("loose.png", false), item("only.png", true), item("wall.png", true)]);
    assert_eq!(names("assets/textures/old", pack_name, "[AssetBrowser]\nhidden_packs = other.fiopak\n"), [item("wall.png", true)]);
    let unticked = "[AssetBrowser]\nhidden_packs = a.fiopak|theme_test.fiopak\n";
    assert_eq!(names("assets/textures", None, unticked), [item("loose.png", false)]);
    assert!(names("assets/textures/old", pack_name, unticked).is_empty());
    let other = dir.join("assets/other.fiopak");
    std::fs::copy(&pack, &other).unwrap();
    let two = fio_app::asset_index::AssetIndex::scan(&dir);
    assert_eq!(ab::only_pack(&two, "theme_test.fiopak").into_iter().collect::<Vec<_>>(), ["other.fiopak"]);
    std::fs::rename(&other, dir.join("assets/editor_tools.fiopak")).unwrap();
    let tools = fio_app::asset_index::AssetIndex::scan(&dir);
    assert!(ab::only_pack(&tools, "theme_test.fiopak").is_empty(), "never hidden");
    assert!(ab::hidden_packs("[AssetBrowser]\nhidden_packs = editor_tools.fiopak\n").is_empty());
    std::fs::remove_file(dir.join("assets/editor_tools.fiopak")).unwrap();

    // Opened by its name, and led to in Play.
    a.console_submit("map next");
    assert_eq!(a.ed.path, Some(maps.join("next.json")), "{:?}", a.ui.console.entries().back());
    a.console_submit("map start");
    a.toggle_play();
    a.follow_level_change(to_next());
    assert!(a.playing() && a.ed.path.as_ref().unwrap().ends_with("maps/next.json"));
    a.toggle_play();

    // Saved, it is a file, and the pack is as it was.
    let was = std::fs::read(&pack).unwrap();
    a.console_submit("spawn light");
    a.save();
    assert!(std::fs::read_to_string(maps.join("next.json")).unwrap().contains("light"));
    assert!(was == std::fs::read(&pack).unwrap());
    std::fs::remove_file(maps.join("next.json")).unwrap();

    // Without the pack: not listed, not found, and nothing falls over.
    std::fs::remove_file(&pack).unwrap();
    assert_eq!(listed(), ["start.json"]);
    assert!(fio_app::forms::start_names(&dir, "next").is_empty());
    a.console_submit("map start");
    a.console_submit("map next");
    assert!(a.ed.path.as_ref().unwrap().ends_with("maps/start.json"), "it stays where it is");
    a.toggle_play();
    a.follow_level_change(to_next());
    assert!(a.playing() && a.ed.path.as_ref().unwrap().ends_with("maps/start.json"));
    a.toggle_play();
    std::fs::remove_dir_all(&dir).unwrap();
}

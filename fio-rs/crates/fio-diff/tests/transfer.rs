//! A world packed in one Fio and played in another: everything it uses goes
//! with it, and what the other has under the same names stays out of it.
//! (Its own process: the user's folder and the played package are global.)

use fio_format::package_export::{export, Hooks, Progress};
use fio_format::package_session::PackageSession;
use fio_format::{asset_archive, user_files};
use fio_json::Map;
use fio_sim::assets::{Assets, Stamp};
use std::path::Path;

fn write(root: &Path, files: &[(&str, &str)]) {
    for (name, text) in files {
        let full = root.join(name);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, text).unwrap();
    }
}

const START: &str = r#"{"version": 3, "brushes": [
 {"id": "a", "name": "wall", "pos": [0, 0, 0], "size": [64, 64, 64], "textures": {"north": "brick.png", "south": "Shout.PNG"},
  "gui_faces": {"north": {"size": [64, 64], "background": "panel.png", "elements": [
    {"type": "image", "image": "sub/face.gif", "rect": [0, 0, 9, 9]}, {"type": "image", "image": "@dot"},
    {"type": "image", "image": "lost.png"}]}}},
 {"id": "b", "name": "button", "pos": [0, 0, 0], "size": [8, 8, 8], "_io_connections": [
  {"output": "OnPress", "target": "wall", "input": "ShowGuiImage", "parameter": "alert.png"},
  {"output": "OnPress", "target": "change", "input": "ChangeLevel", "parameter": "wired"}]}],
 "things": [
 {"type": "playerstart", "pos": [0, 40, 0], "properties": {"name": "start", "id": "s"}},
 {"type": "speaker", "pos": [0, 0, 0], "properties": {"name": "horn", "id": "h", "sound_file": "horn.wav"}},
 {"type": "logic_camera", "pos": [0, 0, 0], "properties": {"name": "film", "id": "f", "cutscene_file": "cutscenes/mine.json"}},
 {"type": "logic_command", "pos": [0, 0, 0], "properties": {"name": "go", "id": "g", "command": "god; map typed"}}]}"#;
const PLAIN: &str = r#"{"version": 3, "brushes": [], "things": [{"type": "playerstart", "pos": [0, 40, 0], "properties": {"name": "start"}}]}"#;

#[test]
fn a_world_goes_whole_from_one_fio_to_another() {
    let dir = std::env::temp_dir().join(format!("fio-transfer-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (a, user, b) = (dir.join("a"), dir.join("a-user"), dir.join("b"));
    write(&a, &[
        ("maps/start.json", START),
        ("maps/wired.json", PLAIN),
        ("maps/typed.json", PLAIN),
        ("maps/other.json", PLAIN),
        ("assets/textures/brick.png", "a's brick"),
        ("assets/textures/brick_n.png", "a's bumps"),
        ("assets/textures/brick.mat.json", "{}"),
        ("assets/textures/unused.png", "unused"),
        ("assets/textures/shout.png", "shout"),
        ("assets/sprites/stock.png", "old stock"),
        ("assets/sounds/horn.wav", "a's horn"),
    ]);
    // What a built Fio keeps in the user's own folder.
    write(&user, &[
        ("assets/textures/panel.png", "panel"),
        ("assets/textures/sub/face.gif", "face"),
        ("assets/textures/alert.png", "alert"),
        ("cutscenes/mine.json", r#"{"camera": [], "events": [{"type": "image", "image": "assets/textures/title.png"}]}"#),
        ("assets/textures/title.png", "title"),
    ]);
    user_files::set(&a, Some(user));
    let hooks = Hooks { own_maps: &[], font_file: &|_| String::new() };
    let file = dir.join("world.fiopak");
    let done = export(&a, &file, &Map::new(), &a.join("maps/start.json"), &hooks, &Progress::default()).unwrap();
    assert_eq!((done.maps, done.cutscenes), (3, 1), "{:?}", done.warnings);
    assert_eq!(done.warnings, ["Missing asset: lost.png"]);
    user_files::set(&a, None);
    std::fs::remove_dir_all(&a).unwrap();

    // Only the file reaches the other Fio, which has a brick and a horn too.
    write(&b, &[
        ("maps/.keep", ""),
        ("assets/textures/brick.png", "b's brick"),
        ("assets/sounds/horn.wav", "b's horn"),
        ("assets/sprites/stock.png", "new stock"),
    ]);
    let session = PackageSession::open(&file).unwrap();
    let mut assets = Assets::new(&b);
    let mut read = |n: &str| assets.bytes(&format!("assets/{n}")).map(|v| String::from_utf8(v).unwrap());
    assert_eq!(read("textures/brick.png").as_deref(), Some("b's brick"));
    asset_archive::set_package(&b, Some(&session.path));
    for (name, text) in [
        ("textures/brick.png", "a's brick"),
        ("textures/brick_n.png", "a's bumps"),
        ("textures/brick.mat.json", "{}"),
        ("textures/panel.png", "panel"),
        ("textures/Shout.PNG", "shout"),
        ("textures/sub/face.gif", "face"),
        ("textures/alert.png", "alert"),
        ("textures/title.png", "title"),
        ("sounds/horn.wav", "a's horn"),
    ] {
        assert_eq!(read(name).as_deref(), Some(text), "{name}");
    }
    // What no world names stays at home.
    assert_eq!(read("textures/unused.png"), None);
    assert_eq!(read("sprites/stock.png").as_deref(), Some("new stock"));
    assert!(matches!(assets.stamp("assets/textures/brick.png"), Some(Stamp::Member { .. })));
    assert_eq!(assets.bytes_deferred("assets/textures/brick.png").unwrap().finish().unwrap(), b"a's brick");
    for map in ["maps/start.json", "maps/wired.json", "maps/typed.json"] {
        assert!(session.load_map(map).unwrap().1.is_none(), "{map}");
    }
    assert_eq!(session.member("maps/Wired.json").as_deref(), Some("maps/wired.json"));
    assert!(fio_sim::cutscene::load_cutscene_file(&b, "cutscenes/mine.json").is_some());
    // The wires still lead where they did: by the same UUIDs.
    let (level, _) = session.load_map("maps/start.json").unwrap();
    let ids: Vec<&str> = level.get("brushes").unwrap().as_array().unwrap().iter().filter_map(|b| b.get("id")?.as_str()).collect();
    assert_eq!(ids, ["a", "b"]);

    // Its end gives this Fio its own back.
    asset_archive::set_package(&b, None);
    let brick = Assets::new(&b).bytes("assets/textures/brick.png");
    assert_eq!(brick.as_deref(), Some(&b"b's brick"[..]));
    std::fs::remove_dir_all(&dir).unwrap();
}

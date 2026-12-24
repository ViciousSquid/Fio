//! A map's terrain paint and stamps are kept in `<map>.paint` beside it
//! (`terrain_stamp.split_level`, `join_level`): saved and opened again,
//! nothing of them is lost.

use fio_editor::{default_registry, Editor};
use fio_entities::{EntityContext, RandomIds};

fn open(path: &std::path::Path) -> Editor {
    Editor::open(path, default_registry(None), EntityContext::new(Box::new(RandomIds::new()))).unwrap()
}

#[test]
fn paint_is_read_back_and_kept_by_the_next_save() {
    let dir = std::env::temp_dir().join(format!("fio-paint-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let map = dir.join("hill.json");
    let stamp = r#"{"id": "s1", "texture": "x.png", "u": 0.5, "v": 0.25, "size": 64.0}"#;
    let text = format!(r#"{{"brushes": [], "things": [], "terrain_data": {{"resolution": 3, "paint_stamps": [{stamp}]}}}}"#);
    std::fs::write(&map, text).unwrap();

    let mut ed = open(&map);
    let whole = ed.level_data();
    ed.save_as(&map).unwrap();
    let paint = map.with_extension("paint");
    assert!(paint.is_file());
    let saved = std::fs::read(&paint).unwrap();
    assert!(!std::fs::read_to_string(&map).unwrap().contains("x.png"));

    let mut again = open(&map);
    assert!(again.load_errors.is_empty(), "{:?}", again.load_errors);
    let terrain = |v: &fio_json::Value| v.get("terrain_data").cloned();
    assert_eq!(terrain(&again.level_data()), terrain(&whole));
    again.save().unwrap();
    assert_eq!(std::fs::read(&paint).unwrap(), saved);

    // Gone: the map says so and opens unpainted.
    std::fs::remove_file(&paint).unwrap();
    let bare = open(&map);
    assert_eq!(bare.load_errors, ["hill.paint was not found so this map will not display paint/stamps"]);
    std::fs::remove_dir_all(&dir).unwrap();
}

//! What a map shows is loaded first (`loading.rs`): someone who is quicker
//! than the rest of it. Play pressed at once, with `preload_assets` on and
//! off, and the editor's streaming switched off at once.

use crate::{headless_app, App};
use fio_app::models::{Model, Models};
use fio_app::scene::Scene;
use fio_app::textures::Textures;
use fio_editor::Editor;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// A Big World map: a floor with the player on it, and far from them a brush
/// with a texture and a prop of its own.
const MAP: &str = r#"{"version": 5, "brushes": [
    {"id": "floor", "pos": [0, -32, 0], "size": [512, 64, 512], "textures": {"top": "near.png"}},
    {"id": "far", "pos": [60000, 0, 0], "size": [64, 64, 64], "textures": {"top": "far.png"}}],
  "things": [
    {"type": "playerstart", "pos": [0, 40, 0], "properties": {"name": "start", "id": "s"}},
    {"type": "BigWorldSettings", "pos": [0, 0, 0], "properties": {"id": "bw", "name": "bw", "activation_radius": 1024.0, "deactivation_radius": 1024.0}},
    {"type": "prop", "pos": [60000, 90, 0], "properties": {"name": "p", "id": "p", "render_mode": "model", "model_path": "assets/models/far.obj"}}]}"#;

/// The app as it is when the map's first picture is on the screen.
fn app(tag: &str, preload: bool) -> (App, PathBuf) {
    let dir = std::env::temp_dir().join(format!("fio-start-up-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for folder in ["maps", "assets/textures", "assets/models"] {
        std::fs::create_dir_all(dir.join(folder)).unwrap();
    }
    std::fs::write(dir.join("maps/big.json"), MAP).unwrap();
    for name in ["near", "far"] {
        let img = image::RgbaImage::from_pixel(64, 64, image::Rgba([90, 9, 9, 255]));
        let to = dir.join(format!("assets/textures/{name}.png"));
        img.save(to).unwrap();
    }
    let ball = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../assets/models/ball.obj");
    std::fs::copy(ball, dir.join("assets/models/far.obj")).unwrap();
    let ini = format!("[Editor]\npreload_assets = {preload}\n");
    std::fs::write(dir.join("settings.ini"), ini).unwrap();
    let ed = Editor::open(
        dir.join("maps/big.json"),
        fio_editor::default_registry(None),
        crate::new_context(),
    );
    let mut a = headless_app(ed.unwrap(), dir.clone());
    assert_eq!(a.ui.settings.prefs.preload_assets, preload);
    a.cam.pos = [0.0, 100.0, 0.0];
    a.scene.textures = Some(Textures::new(&dir));
    a.scene.models = Some(Models::new(&dir));
    a.rest_waits = true;
    a.show_first();
    a.sync_scene();
    let far = |a: &App| (a.ed.world.brushes.is_parked(1), has(a, "far.png"));
    assert_eq!(far(&a), (true, false));
    assert!(!has_prop(&a));
    (a, dir)
}

/// Whether the pixels of a texture have come.
fn has(a: &App, name: &str) -> bool {
    let t = a.scene.textures.as_ref().unwrap();
    let id = t.lookup(name).expect("asked for").0;
    t.ready.iter().any(|r| r.1 == id)
}

/// Whether the prop's model has. (The editor's own are not in this project.)
fn has_prop(a: &App) -> bool {
    let models = &a.scene.models.as_ref().unwrap().cache.models;
    models.iter().any(|m| matches!(m, Model::Ready { .. }))
}

/// Frames until `done`.
fn until(a: &mut App, what: &str, done: impl Fn(&App) -> bool) {
    let since = Instant::now();
    while !done(a) {
        assert!(since.elapsed() < Duration::from_secs(60), "{what}");
        a.poll_loading();
        a.sync_scene();
        a.scene.textures.as_mut().unwrap().poll();
        a.rest_has_come();
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn play_pressed_at_once_waits_for_the_rest() {
    let (mut a, dir) = app("play", true);
    a.toggle_play();
    assert!(a.playing() && a.loading.is_some());
    assert!(a.world_paused(), "no tick before it has all come");
    assert!(!a.warm_waits, "the collision is wanted now");
    until(&mut a, "the panel goes", |a| a.loading.is_none());
    assert!(has(&a, "far.png") && has_prop(&a));
    assert!(!a.world_paused());
    // Played again, there is nothing to wait for.
    a.toggle_play();
    a.toggle_play();
    assert!(a.playing() && a.loading.is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `[Editor] preload_assets` off: nothing is waited for, and it all comes.
#[test]
fn without_preload_play_starts_at_once_and_the_rest_comes() {
    let (mut a, dir) = app("no-preload", false);
    a.toggle_play();
    assert!(a.playing() && a.loading.is_none() && !a.world_paused());
    until(&mut a, "the rest", |a| a.rest_since.is_none());
    assert!(has(&a, "far.png") && has_prop(&a));
    std::fs::remove_dir_all(&dir).unwrap();
}

/// View > Camera > Editor > Streaming "Off", before anything of the rest was
/// asked for: the scene is that of a map never streamed.
#[test]
fn streaming_off_at_once_shows_the_whole_world() {
    let (mut a, dir) = app("whole", true);
    let near = a.scene.triangle_count();
    a.editor_stream.choose(false);
    a.sync_scene();
    let mut whole = Scene::new();
    whole.set_editing(true);
    whole.textures = Some(Textures::new(&dir));
    whole.sync(&mut a.ed.world, &[]);
    assert!(a.scene.triangle_count() > near);
    assert_eq!(a.scene.triangle_count(), whole.triangle_count());
    a.load_rest();
    assert!(a.warm_waits, "the collision after the pictures");
    until(&mut a, "the rest", |a| a.rest_since.is_none());
    assert!(!a.warm_waits);
    assert!(has(&a, "far.png") && has_prop(&a));
    std::fs::remove_dir_all(&dir).unwrap();
}

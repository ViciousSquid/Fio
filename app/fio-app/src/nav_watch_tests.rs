//! A scout that is watched, in a window-less app: the lift it rides is drawn
//! elsewhere, and nothing in the map knows of it.

use std::path::PathBuf;

use fio_app::preview::Carried;
use fio_editor::{Command, Editor};
use fio_json::Value;
use fio_world::Handle;

use crate::{headless_app, App};

struct Lifts {
    app: App,
    dir: PathBuf,
    ctx: egui::Context,
    time: f64,
}

/// All that the show must leave alone: the map, its navigation, whether it is
/// saved, and what can be undone.
type Kept = (Value, String, bool, bool, usize, u64);

impl Lifts {
    /// Fio's own map of a lift between three floors.
    fn new(tag: &str) -> Lifts {
        let root = fio_sim::assets::default_project_root();
        let dir = std::env::temp_dir().join(format!("fio-nav-watch-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("maps")).unwrap();
        let map = dir.join("maps/lift.json");
        std::fs::copy(root.join("maps/Elevator_Test.json"), &map).unwrap();
        std::fs::write(dir.join("settings.ini"), "[Editor]\n").unwrap();
        let cx = fio_entities::EntityContext::deterministic();
        let ed = Editor::open(&map, fio_editor::default_registry(Some(&root)), cx).unwrap();
        let mut app = headless_app(ed, dir.clone());
        app.nav_map_changed();
        app.open_navigation(true);
        Lifts {
            app,
            dir,
            ctx: egui::Context::default(),
            time: 1.0,
        }
    }

    /// A frame, `secs` after the last.
    fn frame(&mut self, secs: f64) {
        self.time += secs;
        self.app.nav_refresh(self.time, &self.ctx.clone());
    }

    /// One is sent and is back: it is watched from now on.
    fn sent(&mut self) {
        self.app.nav_scout(false);
        self.back();
        assert!(self.app.ui.nav.watch.on(), "{}", self.app.ui.status);
    }

    fn back(&mut self) {
        let begun = std::time::Instant::now();
        while self.app.ui.nav.scout.is_some() {
            assert!(begun.elapsed().as_secs() < 60, "{}", self.app.ui.status);
            self.frame(0.0);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    fn away(&self) -> Vec<Handle> {
        let lifts = self.app.ui.nav.watch.lifts();
        lifts
            .into_iter()
            .flat_map(Carried::away)
            .map(|a| a.0)
            .collect()
    }

    /// Until the lift is on its way.
    fn riding(&mut self) {
        self.sent();
        while self.away().is_empty() {
            self.frame(0.05);
            assert!(self.app.ui.nav.watch.on(), "it rides at some time");
        }
    }

    fn kept(&self) -> Kept {
        let ed = &self.app.ed;
        let nav = format!("{:?}", ed.navigation);
        let unsaved = (ed.is_modified(), self.app.nav_unsaved());
        let steps = ed.history.undo_len();
        (
            ed.level_data(),
            nav,
            unsaved.0,
            unsaved.1,
            steps,
            ed.undo_serial(),
        )
    }

    fn is_over(&self) -> bool {
        !self.app.ui.nav.watch.on() && self.app.ui.nav.watch.lifts().is_none()
    }
}

impl Drop for Lifts {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn the_lift_goes_with_it_and_the_map_stays_as_it_is() {
    let mut w = Lifts::new("map");
    let file = std::fs::read(w.dir.join("maps/lift.json")).unwrap();
    w.sent();
    // The mesh is there before any of the way is seen.
    assert!(w.app.nav_doc().meshes[0].nodes.len() > 6);
    let kept = w.kept();
    let world = &w.app.ed.world;
    let named = |name: &str| {
        let all = &world.brushes.records;
        let row = all
            .iter()
            .position(|r| r.get("name").and_then(Value::as_str) == Some(name));
        world.brushes.handle(row.unwrap())
    };
    let (lift, wall, shaft) = (named("Lift"), named("Lift_Wall_W"), named("Shaft_West"));
    let (mut frames, mut highest, mut lamps) = (0, 0.0f64, 0);
    let mut last: Option<f64> = None;
    while w.app.ui.nav.watch.on() {
        w.frame(1.0 / 60.0);
        frames += 1;
        assert!(frames < 60 * 40, "it ends");
        let Some(lifts) = w.app.ui.nav.watch.lifts() else {
            continue;
        };
        use fio_physics::MoverRuntime;
        let up = lifts.runtime(lift).map_or(0.0, |r| r.centre[1] + 8.0);
        assert!(lifts.runtime(shaft).is_none());
        assert_eq!(
            up == 0.0,
            lifts.runtime(wall).is_none(),
            "its walls go along"
        );
        if let Some(r) = lifts.runtime(wall) {
            assert!((r.centre[1] - 100.0 - up).abs() < 1e-9 && r.centre[0] == -218.0);
            lamps = lamps.max(lifts.lights().len());
        }
        assert!((up - last.unwrap_or(up)).abs() < 5.0, "it glides");
        last = Some(up);
        highest = highest.max(up);
    }
    assert!((highest - 512.0).abs() < 4.0, "{highest}");
    assert_eq!(lamps, 2, "and the lights in it");
    assert!(frames > 60 * 4 && w.is_over());
    assert!(w.kept() == kept, "nothing of the map has changed");
    assert_eq!(std::fs::read(w.dir.join("maps/lift.json")).unwrap(), file);
    // One step takes the whole mesh away.
    w.app.edit_now(Command::Undo);
    assert!(w.app.nav_doc().is_empty() && !w.app.ed.is_modified());
}

/// While the lift is between two floors: whatever stops the show puts it back
/// at once, and the map is what it was.
#[test]
fn whatever_stops_it_puts_the_lift_back() {
    let mut w = Lifts::new("stop");
    w.riding();
    let kept = w.kept();
    w.app.nav_scout_stop();
    assert!(w.is_over() && w.kept() == kept);
    w.frame(0.1);
    assert!(w.is_over());

    w.riding();
    let kept = w.kept();
    w.app.open_navigation(false);
    assert!(w.is_over() && w.kept() == kept);
    w.app.open_navigation(true);

    // The mesh is edited, and the map is.
    w.riding();
    assert!(w.app.nav_edit("Move node", 0, |nav| {
        nav.meshes[0].nodes[0].pos[0] += 1.0;
        true
    }));
    w.frame(0.0);
    assert!(w.is_over());
    w.app.edit_now(Command::Undo);
    w.riding();
    let lamp = w
        .app
        .ed
        .world
        .lookup_id("a4afa15b-189a-57a7-af45-a5db56fc3f6e")
        .unwrap();
    let gone = Command::RemoveObjects {
        label: "Delete".into(),
        objects: vec![lamp],
    };
    w.app.edit_now(gone);
    w.frame(0.0);
    assert!(w.is_over(), "even with the lift gone");
    w.app.edit_now(Command::Undo);

    w.riding();
    let map = w.app.ed.level_data();
    w.app.toggle_play();
    assert!(w.app.playing() && w.is_over());
    w.app.toggle_play();
    assert!(w.is_over() && w.app.ed.level_data() == map);

    w.riding();
    w.app.nav_map_changed();
    assert!(w.is_over());
}

#[test]
fn escape_ends_it_and_a_second_is_seen_beside_the_first() {
    let mut w = Lifts::new("both");
    w.sent();
    // One for those who fly, while the first is watched.
    let watch = std::mem::take(&mut w.app.ui.nav.watch);
    w.app.nav_scout(true);
    w.app.ui.nav.watch = watch;
    w.back();
    assert_eq!(w.app.ui.nav.watch.scouts().count(), 2);
    let input = egui::RawInput {
        events: vec![egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    };
    let app = &mut w.app;
    let mut out = w.ctx.run_ui(input, |ui| app.nav_keys_pressed(ui));
    out.textures_delta.clear();
    assert!(w.is_over() && !w.app.nav_doc().meshes.iter().any(|m| m.nodes.is_empty()));
}

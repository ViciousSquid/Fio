//! Tools > Autocaulk on a window-less app: what its first page offers, and
//! what each choice does.

use crate::{headless_app, App};
use egui::{pos2, vec2, Event, PointerButton, Rect};
use fio_editor::{Command, Editor};
use fio_json::Value;
use fio_world::ObjectRef;

const HIDE: &str = "Hide faces nobody can see";
const BACK: &str = "Give inside faces a texture back";
const CLIP: &str = "Add collision clip brushes";
const LAMPS: &str = "Same light with less overlap";
const ONLY: &str = "Only the selected brushes";

/// A closed room with six pipes along a wall, twelve lamps that reach far
/// beyond it and somebody in it.
fn map() -> String {
    let mut brushes = Vec::new();
    let mut block = |name: &str, lo: [f64; 3], hi: [f64; 3]| {
        let mid: [f64; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
        let size: [f64; 3] = std::array::from_fn(|k| hi[k] - lo[k]);
        let faces = ["north", "south", "east", "west", "top", "down"];
        let faces = faces.map(|f| format!(r#""{f}": "wall.jpg""#)).join(", ");
        brushes.push(format!(
            r#"{{"id": "{name}", "name": "{name}", "pos": {mid:?}, "size": {size:?}, "textures": {{{faces}}}}}"#
        ));
    };
    block("floor", [-16.0, -16.0, -16.0], [528.0, 0.0, 528.0]);
    block("ceiling", [-16.0, 256.0, -16.0], [528.0, 272.0, 528.0]);
    block("west", [-16.0, 0.0, -16.0], [0.0, 256.0, 528.0]);
    block("east", [512.0, 0.0, -16.0], [528.0, 256.0, 528.0]);
    block("north", [0.0, 0.0, -16.0], [512.0, 256.0, 0.0]);
    block("south", [0.0, 0.0, 512.0], [512.0, 256.0, 528.0]);
    for i in 0..6 {
        let x = 100.0 + f64::from(i) * 20.0;
        block(&format!("pipe {i}"), [x, 0.0, 0.0], [x + 10.0, 200.0, 10.0]);
    }
    let mut things = vec![
        r#"{"type": "playerstart", "pos": [256, 40, 256], "properties": {"type": "playerstart", "name": "start", "primary": true}}"#.to_string(),
    ];
    for (i, x) in [60, 190, 320, 450].into_iter().enumerate() {
        for (j, z) in [80, 256, 430].into_iter().enumerate() {
            things.push(format!(
                r#"{{"type": "light", "pos": [{x}, 200, {z}], "properties": {{"type": "light", "id": "L{i}{j}", "name": "L{i}{j}", "colour": [255, 240, 220], "intensity": 1.5, "radius": 700.0, "state": "on"}}}}"#
            ));
        }
    }
    let (brushes, things) = (brushes.join(","), things.join(","));
    format!(r#"{{"version": 5, "brushes": [{brushes}], "things": [{things}]}}"#)
}

/// What a map is made of, as far as Autocaulk changes it: faces with nodraw,
/// clip brushes, and lamps that no longer reach 700.
type Made = (usize, usize, usize);

struct Desk {
    app: App,
    ctx: egui::Context,
    time: f64,
    /// Every text the last frame drew, and where.
    texts: Vec<(String, Rect)>,
}

impl Desk {
    fn new(tag: &str) -> Desk {
        let name = format!("fio-autocaulk-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("maps")).unwrap();
        std::fs::write(dir.join("maps/room.json"), map()).unwrap();
        let root = fio_sim::assets::default_project_root();
        let ed = Editor::open(
            &dir.join("maps/room.json"),
            fio_editor::default_registry(Some(&root)),
            fio_entities::EntityContext::deterministic(),
        )
        .unwrap();
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &root, 9.0);
        let mut app = headless_app(ed, dir);
        app.egui_ctx = ctx.clone();
        let mut d = Desk {
            app,
            ctx,
            time: 0.0,
            texts: Vec::new(),
        };
        d.open();
        d
    }

    fn open(&mut self) {
        self.app.open_autocaulk();
        self.frame(vec![]);
        self.frame(vec![]);
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.1;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 900.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        let mut out = self
            .ctx
            .run_ui(input, |ui| app.autocaulk_window(&ui.ctx().clone()));
        out.textures_delta.clear();
        self.app.sim_home();
        self.texts.clear();
        for s in &out.shapes {
            if let egui::Shape::Text(t) = &s.shape {
                let r = Rect::from_min_size(t.pos, t.galley.size());
                if s.clip_rect.intersects(r) {
                    self.texts.push((t.galley.text().to_string(), r));
                }
            }
        }
    }

    fn at(&self, text: &str) -> Option<egui::Pos2> {
        let found = self.texts.iter().find(|(t, _)| t.starts_with(text));
        found.map(|(_, r)| r.center())
    }

    fn click(&mut self, text: &str) {
        let pos = self
            .at(text)
            .unwrap_or_else(|| panic!("no {text:?} in {:?}", self.texts));
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frame(vec![]);
    }

    /// Frames until `text` is there; as long as it takes, if it gets on.
    fn wait(&mut self, text: &str) {
        let says = |d: &Desk| d.texts.iter().map(|t| t.0.clone()).collect::<Vec<_>>();
        let (mut last, mut since) = (says(self), std::time::Instant::now());
        while since.elapsed().as_secs() < 120 {
            if self.at(text).is_some() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
            self.frame(vec![]);
            let now = says(self);
            if now != last {
                (last, since) = (now, std::time::Instant::now());
            }
        }
        panic!("no {text:?} in {:?}", self.texts);
    }

    /// Analyse, do it, and wait until it is done.
    fn run(&mut self, apply: &str) {
        self.run_again("Analyse map", apply);
    }

    fn run_again(&mut self, analyse: &str, apply: &str) {
        self.click(analyse);
        self.wait(apply);
        self.click(apply);
        self.wait("Undo");
    }

    fn select(&mut self, n: usize) {
        let all = &self.app.ed.world.brushes;
        let some = (0..n).map(|i| ObjectRef::Brush(all.handle(i))).collect();
        self.app.edit_now(Command::Select(some));
        self.frame(vec![]);
    }

    fn made(&self) -> Made {
        let w = &self.app.ed.world;
        let faces = w.brushes.records.iter();
        let faces = faces.flat_map(|b| fio_geometry::faces::face_textures(b));
        let (mut nodraw, mut clip) = (0, 0);
        for f in faces {
            nodraw += usize::from(f.contains("nodraw"));
            clip += usize::from(f.contains("clip"));
        }
        let radius = |p: &fio_json::Map| p.get("radius").and_then(Value::as_f64);
        let lamps = w.things.props.iter().filter_map(|p| radius(p));
        (nodraw, clip, lamps.filter(|r| *r != 700.0).count())
    }
}

#[test]
fn everything_there_is_to_choose_is_on_the_first_page() {
    let mut d = Desk::new("first");
    for text in [HIDE, BACK, CLIP, LAMPS, ONLY, "Analyse map"] {
        assert!(d.at(text).is_some(), "no {text:?} in {:?}", d.texts);
    }
    // Nothing ticked, nothing to analyse.
    d.click(HIDE);
    d.click("Analyse map");
    assert!(d.at(HIDE).is_some(), "it began: {:?}", d.texts);
    d.click(LAMPS);
    d.click("Analyse map");
    assert!(d.at(HIDE).is_none(), "it did not begin: {:?}", d.texts);
}

#[test]
fn faces_alone_are_what_it_does_unless_asked() {
    let mut d = Desk::new("faces");
    d.run("Apply nodraw");
    let (nodraw, clip, lamps) = d.made();
    assert!(nodraw >= 30 && clip == 0 && lamps == 0, "{:?}", d.made());
}

#[test]
fn clip_brushes_alone_hide_no_face() {
    let mut d = Desk::new("clip");
    d.click(HIDE);
    d.click(CLIP);
    d.run("Add 1 clip brush");
    let (nodraw, clip, lamps) = d.made();
    assert!(nodraw == 0 && clip > 0 && lamps == 0, "{:?}", d.made());
    d.click("Undo");
    assert_eq!(d.made(), (0, 0, 0));
}

#[test]
fn lamps_alone_hide_no_face() {
    let mut d = Desk::new("lamps");
    d.click(HIDE);
    d.click(LAMPS);
    d.run("Change ");
    let (nodraw, clip, lamps) = d.made();
    assert!(nodraw == 0 && clip == 0 && lamps >= 6, "{:?}", d.made());
    d.click("Undo");
    assert_eq!(d.made(), (0, 0, 0));
}

#[test]
fn all_at_once_and_one_undo_takes_all_of_it_back() {
    let mut d = Desk::new("all");
    d.click(CLIP);
    d.click(LAMPS);
    d.run("Apply all 3");
    let (nodraw, clip, lamps) = d.made();
    assert!(nodraw >= 30 && clip > 0 && lamps >= 6, "{:?}", d.made());
    d.click("Undo");
    assert_eq!(d.made(), (0, 0, 0));
}

#[test]
fn the_selected_brushes_or_the_whole_map() {
    let mut d = Desk::new("selected");
    d.run("Apply nodraw");
    let whole = d.made().0;
    d.click("Undo");
    // With nothing selected the tick does nothing.
    d.open();
    d.click(ONLY);
    d.run("Apply nodraw");
    assert_eq!(d.made().0, whole);
    d.click("Undo");
    // The floor and the ceiling, as ever when brushes are selected; clip
    // brushes and lamps are for the whole map.
    d.open();
    d.select(2);
    assert!(
        d.at("Only the selected brushes (2)").is_some(),
        "{:?}",
        d.texts
    );
    d.click(CLIP);
    d.click(LAMPS);
    d.run("Apply nodraw");
    let (some, clip, lamps) = d.made();
    assert!(
        some > 0 && some < whole && clip == 0 && lamps == 0,
        "{:?}",
        d.made()
    );
    d.click("Undo");
    // And all of it, with the same two selected.
    d.open();
    d.select(2);
    d.click(ONLY);
    d.click(CLIP);
    d.click(LAMPS);
    d.run("Apply all 3");
    let (all, clip, lamps) = d.made();
    assert!(all >= whole && clip > 0 && lamps >= 6, "{:?}", d.made());
}

/// Who moves a wall has it selected: Analyse again is for the whole map all
/// the same, clip brushes and lamps too.
#[test]
fn analyse_again_after_a_wall_was_moved_is_for_the_whole_map() {
    let mut d = Desk::new("again");
    d.click(CLIP);
    d.click(LAMPS);
    d.click("Analyse map");
    d.wait("Apply all 3");
    d.select(1);
    d.app.edit_now(Command::Nudge {
        view: fio_editor::ViewKind::Top,
        arrow: fio_editor::Arrow::Left,
        shift: false,
    });
    d.frame(vec![]);
    d.frame(vec![]);
    d.run_again("Analyse again", "Apply all 3");
    let (nodraw, clip, lamps) = d.made();
    assert!(nodraw >= 30 && clip > 0 && lamps >= 6, "{:?}", d.made());
}

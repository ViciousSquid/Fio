//! The Settings window's Advanced tab on a window-less app.

use crate::settings_ui::SettingsWin;
use crate::{headless_app, App};
use egui::{pos2, vec2, Event, PointerButton, Rect};
use fio_app::antialias::Antialias;
use fio_app::graphics::{Graphics, Knob, AUTO, ROWS, SECTION};
use fio_app::quality::{Lighting, Quality, KEY, LEVELS};
use fio_app::settings::get_ini;
use fio_editor::Editor;

const MAP: &str = r#"{"version": 5, "brushes": [
  {"id": "b", "name": "b", "pos": [0, 0, 200], "size": [64, 64, 64]}], "things": []}"#;

struct Desk {
    app: App,
    ctx: egui::Context,
    time: f64,
    /// Every text the last frame drew, and where.
    texts: Vec<(String, Rect)>,
    /// Which way [`Desk::scroll_to`] goes first.
    turned: bool,
}

impl Desk {
    fn new(tag: &str, ini: &str) -> Desk {
        Desk::on(tag, ini, MAP)
    }

    fn on(tag: &str, ini: &str, map: &str) -> Desk {
        let name = format!("fio-settings-tab-{tag}-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("maps")).unwrap();
        std::fs::write(dir.join("maps/one.json"), map).unwrap();
        std::fs::write(dir.join("settings.ini"), ini).unwrap();
        let root = fio_sim::assets::default_project_root();
        let ed = Editor::open(
            &dir.join("maps/one.json"),
            fio_editor::default_registry(Some(&root)),
            fio_entities::EntityContext::deterministic(),
        )
        .unwrap();
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &root, 9.0);
        let mut app = headless_app(ed, dir);
        app.egui_ctx = ctx.clone();
        app.open_settings();
        app.ui.settings_win.as_mut().unwrap().tab = 5;
        let mut d = Desk {
            app,
            ctx,
            time: 0.0,
            texts: Vec::new(),
            turned: false,
        };
        d.frame(vec![]);
        d.frame(vec![]);
        d
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.1;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        let mut out = self
            .ctx
            .run_ui(input, |ui| app.settings_window(&ui.ctx().clone()));
        out.textures_delta.clear();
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

    fn win(&self) -> &SettingsWin {
        self.app.ui.settings_win.as_ref().expect("the window")
    }

    fn at(&self, text: &str) -> Option<egui::Pos2> {
        let found = self.texts.iter().find(|(t, _)| t == text);
        found.map(|(_, r)| r.center())
    }

    /// The text of the box `label` stands before.
    fn beside(&self, label: &str) -> &(String, Rect) {
        let l = self.texts.iter().find(|t| t.0 == label);
        let l = l
            .unwrap_or_else(|| panic!("no {label:?} in {:?}", self.texts))
            .1;
        let right = |r: &Rect| r.min.x > l.max.x && (r.center().y - l.center().y).abs() < 4.0;
        let boxes = self.texts.iter().filter(|t| right(&t.1));
        let nearest = boxes.min_by(|a, b| a.1.min.x.total_cmp(&b.1.min.x));
        nearest.expect("a box")
    }

    /// Where the slider named `label` is at `t`, 0 to 1. (Its handle keeps
    /// half its width within.)
    fn on_slider(&self, label: &str, t: f32) -> egui::Pos2 {
        let l = self.texts.iter().find(|(t, _)| t == label);
        let l = l
            .unwrap_or_else(|| panic!("no {label:?} in {:?}", self.texts))
            .1;
        let words = if label == "Quality" { 52.0 } else { 158.0 };
        let (x0, x1) = (l.min.x + words + 14.0, self.beside(label).1.min.x - 14.0);
        pos2(x0 + (x1 - x0) * t, l.center().y)
    }

    /// Click the slider named `label` at `t`.
    fn slide(&mut self, label: &str, t: f32) {
        self.scroll_to(label);
        self.click_at(self.on_slider(label, t));
    }

    fn double_click(&mut self, label: &str) {
        self.scroll_to(label);
        let pos = self.at(label).unwrap();
        // (A click just before would make it three.)
        self.time += 1.0;
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false, true, false] {
            // (Two clicks are one double-click when they come this soon.)
            self.time -= 0.07;
            self.frame(vec![Desk::button(pos, pressed)]);
        }
        self.time += 1.0;
        self.frame(vec![]);
    }

    fn button(pos: egui::Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }
    }

    fn click(&mut self, text: &str) {
        let pos = self
            .at(text)
            .unwrap_or_else(|| panic!("no {text:?} in {:?}", self.texts));
        self.click_at(pos);
    }

    fn click_at(&mut self, pos: egui::Pos2) {
        let button = |pressed| Desk::button(pos, pressed);
        self.frame(vec![Event::PointerMoved(pos)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frame(vec![]);
    }

    /// Wheel the tab until `text` shows whole. (The banner always does.)
    fn scroll_to(&mut self, text: &str) {
        if text == "Quality" {
            return;
        }
        for _ in 0..80 {
            if self.at(text).is_some_and(|p| p.y > 300.0 && p.y < 785.0) {
                return;
            }
            self.wheel(if self.turned { 60.0 } else { -60.0 });
        }
        // (It may be above.)
        self.turned = !self.turned;
        for _ in 0..80 {
            if self.at(text).is_some_and(|p| p.y > 300.0 && p.y < 785.0) {
                return;
            }
            self.wheel(if self.turned { 60.0 } else { -60.0 });
        }
        panic!("{text:?} is nowhere in the tab");
    }

    fn wheel(&mut self, by: f32) {
        self.frame(vec![
            Event::PointerMoved(pos2(800.0, 500.0)),
            Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, by),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: Default::default(),
            },
        ]);
        // (The wheel's turn is spread over some pictures.)
        for _ in 0..4 {
            self.frame(vec![]);
        }
    }
}

/// Every text of the page, from its top to its end.
fn whole_page(d: &mut Desk) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    d.wheel(2000.0);
    for _ in 0..80 {
        for (text, _) in &d.texts {
            if !all.contains(text) {
                all.push(text.clone());
            }
        }
        if d.at("Vignette").is_some_and(|p| p.y < 760.0) {
            return all;
        }
        d.wheel(-60.0);
    }
    panic!("the page has no end");
}

/// Every setting of the renderer is there at every level, each once, with its
/// value alone; what was set by hand is kept.
#[test]
fn the_page_shows_every_setting() {
    let mut d = Desk::new("rows", "[Renderer]\nquality = low\nbloom = False\n");
    assert_eq!(d.app.ui.settings.graphics.lighting(), Lighting::Simple);
    for (level, at) in [(Quality::Low, 0.0), (Quality::High, 0.67)] {
        d.slide("Quality", at);
        assert_eq!(d.win().form.quality(), Some(level));
        assert_eq!(d.beside("Quality").0, level.name());
        let page = whole_page(&mut d);
        for r in ROWS {
            assert!(page.iter().any(|t| t == r.label), "{level:?}: no {}", r.key);
            let now = d.win().form.graphics().get(r.knob);
            assert!(
                now < 0.0 || page.contains(&r.name_of(now)),
                "{}: {now}",
                r.key
            );
        }
        // Those of the window, and the two that are in no table's row.
        for text in [
            "Display Mode:",
            "V-Sync",
            "Dynamic shadows",
            "Texture memory",
            "Detect",
            "Reset",
        ] {
            let there = page.iter().filter(|t| *t == text).count();
            assert_eq!(there, 1, "{level:?}: {text:?}");
        }
        assert_eq!(d.win().form.get(SECTION, "bloom"), "False");
        // The values alone: no word of who chose them.
        let said = |t: &String| t.contains("Auto") || t.contains("(auto)") || t.contains('*');
        assert!(!page.iter().any(said), "{page:?}");
        d.wheel(2000.0);
    }
    d.click("OK");
    let text = d.app.ui.settings.read_text();
    assert_eq!(get_ini(&text, SECTION, "bloom").as_deref(), Some("False"));
    assert_eq!(d.app.ui.settings.graphics.lighting(), Lighting::Full);
    assert!(!d.app.scene.graphics.on(Knob::Bloom));
}

/// Every slider goes to each of its ends, and its value into the form.
#[test]
fn every_slider_moves() {
    let mut d = Desk::new("moves", "[Renderer]\nquality = medium\n");
    for r in ROWS {
        let stops = r.stops();
        for (t, want) in [(1.0, stops[stops.len() - 1]), (0.0, stops[0])] {
            d.slide(r.label, t);
            assert_eq!(d.win().form.graphics().get(r.knob), want.value, "{}", r.key);
            assert_eq!(d.beside(r.label).0, want.label, "{}", r.key);
        }
        d.double_click(r.label);
        assert_eq!(d.win().form.get(SECTION, r.key), AUTO, "{}", r.key);
    }
    assert_eq!(d.win().form.graphics(), Graphics::at(Quality::Medium));
    for (label, section, key) in [
        ("V-Sync", "Display", "vsync"),
        ("Dynamic shadows", SECTION, "shadows_enabled"),
    ] {
        d.slide(label, 0.0);
        assert_eq!(d.win().form.get(section, key), "False");
        d.slide(label, 1.0);
        assert_eq!(d.win().form.get(section, key), "True");
    }
    d.slide("Texture memory", 0.0);
    assert_eq!(d.win().form.get(SECTION, "texture_memory"), "256");
    assert_eq!(d.beside("Texture memory").0, "256 MB");
    d.double_click("Texture memory");
    assert_eq!(d.win().form.get(SECTION, "texture_memory"), AUTO);
}

/// Where the card cannot draw full lighting the banner says so; the file keeps
/// its word.
#[test]
fn a_card_that_cannot_light_in_full_says_so() {
    const WHY: &str = "This graphics card cannot draw full lighting.";
    let mut d = Desk::new("cannot", "[Renderer]\nquality = high\n");
    assert!(d.at(WHY).is_none());
    d.app.ui.settings_win.as_mut().unwrap().full_here = Err("no compute".into());
    d.frame(vec![]);
    assert!(d.at(WHY).is_some());
    let page = whole_page(&mut d);
    assert!(page.iter().any(|t| t == "Bloom"));
    assert_eq!(d.win().form.quality(), Some(Quality::High));
    assert_eq!(d.win().form.graphics().lighting(), Lighting::Full);
}

/// Set with its slider, put in force by OK; Reset puts all back, but for the
/// level.
#[test]
fn a_value_picked_by_hand_is_in_force_after_ok() {
    let mut d = Desk::new("pick", "[Renderer]\nquality = high\nmine = 3\n");
    assert_eq!(d.app.scene.graphics.get(Knob::RenderScale), 100.0);
    d.scroll_to("Render scale");
    assert_eq!(d.beside("Render scale").0, "100%");
    // (Where it stands already: nothing is picked.)
    d.slide("Render scale", 0.6);
    assert_eq!(d.win().form.get(SECTION, "render_scale"), AUTO);
    d.slide("Render scale", 0.2);
    assert_eq!(d.beside("Render scale").0, "67%");
    assert_eq!(d.win().form.get(SECTION, "render_scale"), "67");
    assert_eq!(
        d.app.scene.graphics.get(Knob::RenderScale),
        100.0,
        "not before OK"
    );
    d.click("OK");
    assert!(d.app.ui.settings_win.is_none());
    assert_eq!(d.app.scene.graphics.get(Knob::RenderScale), 67.0);
    let text = d.app.ui.settings.read_text();
    assert_eq!(
        get_ini(&text, SECTION, "render_scale").as_deref(),
        Some("67")
    );
    assert_eq!(get_ini(&text, SECTION, "mine").as_deref(), Some("3"));

    d.app.open_settings();
    d.app.ui.settings_win.as_mut().unwrap().tab = 5;
    d.frame(vec![]);
    d.frame(vec![]);
    d.click("Reset");
    assert_eq!(d.win().form.get(SECTION, "render_scale"), AUTO);
    d.click("OK");
    assert_eq!(
        d.app.ui.settings.graphics,
        fio_app::graphics::Graphics::default()
    );
    assert_eq!(d.app.ui.settings.quality, Some(Quality::High));
}

/// Never touched, Radiosity's box shows what the map or the console has; set
/// by hand it wins over the map's, until all is reset.
#[test]
fn radiosity_follows_until_it_is_set_by_hand() {
    let lit = r#"{"version": 5, "brushes": [], "things": [{"type": "playerstart",
        "pos": [0, 48, 0], "properties": {"name": "s", "id": "s", "primary": true, "radiosity": true}}]}"#;
    let mut d = Desk::on("radiosity", "[Renderer]\nquality = high\n", lit);
    d.app.scene.sync(&mut d.app.ed.world, &[]);
    d.app.scene.sync_radiosity(&d.app.ed.world);
    assert!(d.app.scene.radiosity());
    d.frame(vec![]);
    d.scroll_to("Radiosity");
    assert_eq!(d.beside("Radiosity").0, "On");
    d.slide("Radiosity", 0.0);
    assert_eq!(d.win().form.get(SECTION, "radiosity"), "False");
    d.click("OK");
    assert!(!d.app.scene.radiosity() && d.app.scene.radiosity_followed());
    // Nor when a map is opened, which keeps every other row too.
    d.app.scene.graphics.set(Knob::Particles, 25.0);
    d.app.after_load();
    assert!(!d.app.scene.radiosity() && d.app.scene.radiosity_followed());
    assert_eq!(d.app.scene.graphics.get(Knob::Particles), 25.0);
    // Not the map's command either; the user's own is for the session.
    d.app.console_command("radiosity 1", true);
    assert!(!d.app.scene.radiosity());
    d.app.console_command("radiosity 1", false);
    assert!(d.app.scene.radiosity());
    let mut form = d.app.ui.settings.form();
    form.all_automatic();
    d.app.accept_settings(&form);
    assert!(d.app.scene.radiosity(), "the map's again");
    d.app.console_command("radiosity 0", false);
    assert!(!d.app.scene.radiosity() && !d.app.scene.radiosity_followed());
}

/// A double click gives a slider back to the level.
#[test]
fn what_is_set_by_hand_can_be_given_back() {
    let mut d = Desk::new("back", "[Renderer]\nquality = high\nrender_scale = 70\n");
    // The same key as the console's `antialiasing`.
    d.scroll_to("Antialiasing");
    assert_eq!(d.beside("Antialiasing").0, "Edge filter");
    // A number of the file's own is no step of this row: Automatic.
    assert_eq!(d.beside("Render scale").0, "100%");
    d.slide("Render scale", 0.0);
    assert_eq!(d.win().form.get(SECTION, "render_scale"), "50");
    d.double_click("Render scale");
    assert_eq!(d.win().form.get(SECTION, "render_scale"), AUTO);
    assert_eq!(d.beside("Render scale").0, "100%");
    d.slide("Quality", 1.0);
    assert_eq!(d.win().form.quality(), Some(Quality::Ultra));
    d.double_click("Quality");
    assert_eq!(d.win().form.quality(), None);
    let form = &mut d.app.ui.settings_win.as_mut().unwrap().form;
    form.set(SECTION, "antialiasing", "4".into());
    d.click("OK");
    let now = |d: &Desk| d.app.ui.settings.antialias;
    assert_eq!(now(&d), Antialias::Samples(4));
    let mut form = d.app.ui.settings.form();
    form.all_automatic();
    d.app.accept_settings(&form);
    assert_eq!(now(&d), Antialias::Default);
}

/// The level moves the rows' Automatics at once, before OK, and leaves what
/// was picked by hand.
#[test]
fn a_level_moves_the_automatics_alone() {
    let ini = "[Renderer]\nheat_haze = True\nlowpower_mode = True\nmodel_detail = 100\n";
    let mut d = Desk::new("low", ini);
    assert_eq!(d.app.ui.settings.quality, Some(Quality::Low));
    let g = d.app.ui.settings.graphics;
    assert!(g.on(Knob::HeatHaze) && !g.on(Knob::Caustics));
    let at = |d: &mut Desk, level: Quality, want: [&str; 4]| {
        let form = &mut d.app.ui.settings_win.as_mut().unwrap().form;
        form.set(SECTION, KEY, level.stored().into());
        d.frame(vec![]);
        let labels = [
            "Render scale",
            "Shadow quality",
            "Terrain detail",
            "Object detail",
        ];
        for (label, want) in labels.into_iter().zip(want) {
            d.scroll_to(label);
            assert_eq!(d.beside(label).0, want, "{label} at {level:?}");
        }
    };
    let whole = fio_app::graphics::row(Knob::ModelDetail).name_of(100.0);
    let ground = |v| fio_app::graphics::row(Knob::TerrainDetail).name_of(v);
    let (near, full, far) = (ground(25.0), ground(100.0), ground(150.0));
    at(&mut d, Quality::Low, ["50%", "Low", &near, &whole]);
    at(&mut d, Quality::High, ["100%", "High", &full, &whole]);
    at(&mut d, Quality::Ultra, ["100%", "Very High", &far, &whole]);
    d.click("OK");
    assert_eq!(d.app.ui.settings.quality, Some(Quality::Ultra));
    assert_eq!(d.app.scene.graphics.get(Knob::ShadowSize), 2048.0);
}

/// Every level that is picked is in force at once, and in the file.
#[test]
fn a_level_picked_in_the_menu_is_in_force() {
    let mut d = Desk::new("switch", "[Renderer]\nlowpower_mode = True\nmine = 3\n");
    for level in LEVELS {
        d.app.choose_quality(Some(level));
        assert_eq!(d.app.scene.graphics, fio_app::graphics::Graphics::at(level));
        let text = d.app.ui.settings.read_text();
        assert_eq!(fio_app::quality::asked(&text), Some(level));
        assert_eq!(get_ini(&text, SECTION, "mine").as_deref(), Some("3"));
    }
    d.app.choose_quality(None);
    let text = d.app.ui.settings.read_text();
    assert_eq!(fio_app::quality::asked(&text), None);
    assert_eq!(d.app.ui.settings.level(), Quality::automatic());
}

/// Detect sets all to what suits this machine, shadows on; and says what it
/// found.
#[test]
fn detect_sets_what_suits_this_machine() {
    for ini in [
        "",
        "[Renderer]\nshadows_enabled = False\nbloom = True\n",
        "[Renderer]\nquality = low\ntexture_memory = 700\nrender_scale = 200\n",
    ] {
        let mut d = Desk::new("detect", ini);
        let told = |d: &Desk, how: &str| d.texts.iter().any(|(t, _)| t.starts_with(how));
        assert!(told(
            &d,
            &format!("{} suits this computer: ", Quality::automatic().name())
        ));
        d.click("Detect");
        assert!(told(&d, "Detected, and set to "));
        let form = &d.win().form;
        assert_eq!(form.get(SECTION, "shadows_enabled"), "True");
        assert_eq!(form.get(SECTION, "texture_memory"), AUTO);
        assert_eq!((form.quality(), form.level()), (None, Quality::automatic()));
        assert_eq!(form.graphics(), Graphics::at(Quality::automatic()));
        d.click("OK");
        assert_eq!(d.app.scene.graphics, Graphics::at(Quality::automatic()));
    }
}

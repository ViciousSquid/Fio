//! The Settings window's Advanced tab on a window-less app.

use crate::settings_ui::SettingsWin;
use crate::{headless_app, App};
use egui::{pos2, vec2, Event, PointerButton, Rect};
use fio_app::antialias::Antialias;
use fio_app::graphics::{shown, Knob, Place, Row, AUTO, LOW_POWER_KEY, ROWS, SECTION};
use fio_app::renderers::{Renderer, RENDERERS};
use fio_app::settings::get_ini;
use fio_editor::Editor;

const MAP: &str = r#"{"version": 5, "brushes": [
  {"id": "b", "name": "b", "pos": [0, 0, 200], "size": [64, 64, 64]}], "things": []}"#;

const CLASSIC: &str = "Classic (Forward renderer, low-power targets)";
const ADVANCED: &str = "Advanced (Forward+ with advanced lighting)";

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

    fn click_beside(&mut self, label: &str) {
        let pos = self.beside(label).1.center();
        self.click_at(pos);
    }

    fn click(&mut self, text: &str) {
        let pos = self
            .at(text)
            .unwrap_or_else(|| panic!("no {text:?} in {:?}", self.texts));
        self.click_at(pos);
    }

    fn click_at(&mut self, pos: egui::Pos2) {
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

    /// Wheel the tab until `text` shows whole.
    fn scroll_to(&mut self, text: &str) {
        for _ in 0..80 {
            if self.at(text).is_some_and(|p| p.y > 260.0 && p.y < 800.0) {
                return;
            }
            self.wheel(if self.turned { 60.0 } else { -60.0 });
        }
        // (It may be above.)
        self.turned = !self.turned;
        for _ in 0..80 {
            if self.at(text).is_some_and(|p| p.y > 260.0 && p.y < 800.0) {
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
        if d.at("Reset All").is_some_and(|p| p.y < 800.0) {
            return all;
        }
        d.wheel(-60.0);
    }
    panic!("the page has no end");
}

/// The rows of the renderer in the banner, in both of the groups, and none
/// that it has not; at once when the banner's choice changes, with what was
/// set for the hidden ones kept.
#[test]
fn the_page_shows_what_the_renderer_has() {
    let mut d = Desk::new("rows", "[Renderer]\nrenderer = Classic\nbloom = False\n");
    for renderer in RENDERERS {
        let label = match renderer {
            Renderer::Classic => CLASSIC,
            Renderer::Advanced => ADVANCED,
        };
        if d.at(label).is_none() {
            let other = [CLASSIC, ADVANCED][usize::from(renderer == Renderer::Classic)];
            d.click(other);
            d.click(label);
        }
        assert_eq!(d.win().form.renderer(), renderer);
        let page = whole_page(&mut d);
        let has = |r: &Row| page.iter().any(|t| t == r.label);
        for place in [Place::Quality, Place::Feature] {
            let there: Vec<_> = shown(place, renderer).map(|r| r.key).collect();
            assert!(there.len() > 7, "{there:?}");
            for r in ROWS.iter().filter(|r| r.place == place) {
                assert_eq!(has(r), there.contains(&r.key), "{renderer:?} {}", r.key);
            }
        }
        assert!(ROWS.iter().all(|r| r.place != Place::File || !has(r)));
        // Those the tab always had, and the textures' memory.
        for text in [
            "Texture Filtering",
            "Anisotropy:",
            "Enable V-Sync",
            "Display Mode:",
            "Low-power Mode (reduced shaders)",
            "Enable Dynamic Shadows",
            "Auto-Detect Best Settings",
            "Texture memory:",
        ] {
            assert!(page.iter().any(|t| t == text), "{renderer:?}: no {text:?}");
        }
        assert_eq!(d.win().form.get(SECTION, "bloom"), "False");
        // The values alone: no word of who chose them.
        let said = |t: &String| t.contains("Auto (") || t.contains("(auto)") || t.contains('*');
        assert!(!page.iter().any(said), "{page:?}");
    }
    d.click("OK");
    let text = d.app.ui.settings.read_text();
    assert_eq!(get_ini(&text, SECTION, "bloom").as_deref(), Some("False"));
    assert_eq!(d.app.ui.settings.renderer, Renderer::Advanced);
    assert!(!d.app.scene.graphics.on(Knob::Bloom));
}

/// Where the card cannot run Advanced the banner says so, and it cannot be
/// picked; a file that asks for it keeps its word.
#[test]
fn advanced_cannot_be_picked_where_it_cannot_run() {
    const WHY: &str = "This graphics card cannot run Advanced.";
    let mut d = Desk::new("cannot", "[Renderer]\nrenderer = Classic\n");
    assert!(d.at(WHY).is_none());
    d.app.ui.settings_win.as_mut().unwrap().advanced = Err("no compute".into());
    d.frame(vec![]);
    assert!(d.at(WHY).is_some());
    d.click(CLASSIC);
    d.click(ADVANCED);
    assert_eq!(d.win().form.renderer(), Renderer::Classic);
    // Asked for in the file: Classic's page, and the file's word is kept.
    let form = &mut d.app.ui.settings_win.as_mut().unwrap().form;
    form.set(SECTION, "renderer", "Advanced".into());
    d.frame(vec![]);
    d.frame(vec![]);
    let page = whole_page(&mut d);
    assert!(page.iter().any(|t| t == CLASSIC) && page.iter().all(|t| t != "Bloom"));
    assert_eq!(d.win().form.renderer(), Renderer::Advanced);
}

/// Picked from its box, put in force by OK; the button puts all back, but
/// for the renderer.
#[test]
fn a_value_picked_by_hand_is_in_force_after_ok() {
    let mut d = Desk::new("pick", "[Renderer]\nrenderer = Advanced\nmine = 3\n");
    assert_eq!(d.app.scene.graphics.get(Knob::RenderScale), 100.0);
    d.scroll_to("Render scale:");
    assert_eq!(d.beside("Render scale:").0, "100%");
    d.click_beside("Render scale:");
    d.click("67%");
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
    d.scroll_to("Reset All");
    d.click("Reset All");
    assert_eq!(d.win().form.get(SECTION, "render_scale"), AUTO);
    d.click("OK");
    assert_eq!(
        d.app.ui.settings.graphics,
        fio_app::graphics::Graphics::read("")
    );
    assert_eq!(d.app.ui.settings.renderer, Renderer::Advanced);
}

/// Never touched, Radiosity's box shows what the map or the console has; set
/// by hand it wins over the map's, until all is reset.
#[test]
fn radiosity_follows_until_it_is_set_by_hand() {
    let lit = r#"{"version": 5, "brushes": [], "things": [{"type": "playerstart",
        "pos": [0, 48, 0], "properties": {"name": "s", "id": "s", "primary": true, "radiosity": true}}]}"#;
    let mut d = Desk::on("radiosity", "[Renderer]\nrenderer = Advanced\n", lit);
    d.app.scene.sync(&mut d.app.ed.world, &[]);
    d.app.scene.sync_radiosity(&d.app.ed.world);
    assert!(d.app.scene.radiosity());
    d.frame(vec![]);
    // Shown ticked, so a click unticks it.
    d.scroll_to("Radiosity");
    d.click("Radiosity");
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

/// A checkbox is set by hand both ways; a drop-down's Automatic gives the
/// choice back.
#[test]
fn what_is_set_by_hand_can_be_given_back() {
    let mut d = Desk::new(
        "back",
        "[Renderer]\nrenderer = Advanced\nrender_scale = 67\n",
    );
    d.scroll_to("Mirrors");
    d.click("Mirrors");
    assert_eq!(d.win().form.get(SECTION, "mirrors"), "0");
    d.click("Mirrors");
    assert_eq!(d.win().form.get(SECTION, "mirrors"), "8");
    // The same key as the console's `antialiasing`.
    d.scroll_to("Antialiasing:");
    assert_eq!(d.beside("Antialiasing:").0, "Edge filter");
    d.scroll_to("Render scale:");
    assert_eq!(d.beside("Render scale:").0, "67%");
    d.click_beside("Render scale:");
    // (The list's, over the closed boxes.)
    let entry = d.texts.iter().rev().find(|t| t.0 == "Automatic");
    let pos = entry.expect("the list's first").1.center();
    d.click_at(pos);
    assert_eq!(d.win().form.get(SECTION, "render_scale"), AUTO);
    assert_eq!(d.beside("Render scale:").0, "100%");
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

/// Low-power Mode moves Classic's Automatics at once, before OK, and leaves
/// what was picked by hand; Advanced's never move.
#[test]
fn low_power_mode_moves_classics_automatics_alone() {
    let ini = "[Renderer]\nrenderer = Classic\nheat_haze = True\nlowpower_mode = True\n";
    let mut d = Desk::new("low", ini);
    assert_eq!(d.app.ui.settings.renderer, Renderer::Classic);
    let [classic, advanced] = d.app.ui.settings.graphics;
    assert!(classic.on(Knob::HeatHaze) && !classic.on(Knob::Caustics));
    assert!(advanced.on(Knob::Caustics) && advanced.on(Knob::AmbientOcclusion));
    d.scroll_to("Shadow quality:");
    assert_eq!(d.beside("Shadow quality:").0, "Medium");
    assert_eq!(d.beside("Render scale:").0, "75%");
    let form = &mut d.app.ui.settings_win.as_mut().unwrap().form;
    form.set(SECTION, "renderer", "Advanced".into());
    d.frame(vec![]);
    assert_eq!(d.beside("Shadow quality:").0, "High");
    let form = &mut d.app.ui.settings_win.as_mut().unwrap().form;
    form.set(SECTION, "renderer", "Classic".into());
    d.scroll_to("Low-power Mode (reduced shaders)");
    d.click("Low-power Mode (reduced shaders)");
    assert_eq!(d.win().form.get(SECTION, LOW_POWER_KEY), "False");
    d.scroll_to("Render scale:");
    assert_eq!(d.beside("Render scale:").0, "100%");
}

/// Whichever way the renderer is switched, its own values are in force, with
/// nothing read from the file for it.
#[test]
fn a_switch_of_the_renderer_brings_its_automatics() {
    let mut d = Desk::new("switch", "[Renderer]\nlowpower_mode = True\n");
    d.app.set_renderer(Renderer::Classic, Some(0));
    assert_eq!(d.app.scene.graphics.get(Knob::RenderScale), 75.0);
    std::fs::remove_file(&d.app.ui.settings.path).unwrap();
    d.app.set_renderer(Renderer::Advanced, None);
    assert_eq!(d.app.scene.graphics.get(Knob::RenderScale), 100.0);
    d.app.set_renderer(Renderer::Classic, None);
    assert_eq!(d.app.scene.graphics.get(Knob::RenderScale), 75.0);
}

/// Auto-Detect asks for shadows, never against them, on any machine.
#[test]
fn auto_detect_never_offers_to_switch_shadows_off() {
    for ini in [
        "",
        "[Renderer]\nshadows_enabled = False\n",
        "[Renderer]\nlowpower_mode = True\n",
    ] {
        let mut d = Desk::new("detect", ini);
        d.scroll_to("Auto-Detect Best Settings");
        d.click("Auto-Detect Best Settings");
        while d.at("Yes").is_some() {
            assert!(!d
                .texts
                .iter()
                .any(|(t, _)| t.contains("Dynamic Shadows OFF")));
            d.click("Yes");
        }
        assert_eq!(d.win().form.get(SECTION, "shadows_enabled"), "True");
        assert_eq!(
            d.win().form.low_power(),
            fio_app::machine::low_power().low_power
        );
    }
}

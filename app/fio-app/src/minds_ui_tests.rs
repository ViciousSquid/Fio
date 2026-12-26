//! The Bot Brains window on a window-less app.

use super::*;
use crate::headless_app;
use egui::{Event as Input, PointerButton};

const HALL: &str = r#"{"version": 5, "brushes": [{"pos": [0, -16, 0], "size": [1024, 32, 1024]}],
    "things": [{"type": "pickup", "pos": [200, 32, -100], "properties": {"name": "Ammo"}}]}"#;
const SAID: &str = r#"{"about": {"experience": "Minutes played"}, "minds": {
    "Rook": {"experience": 1234, "aggro": {"Vex": 3},
        "maps": {"hall": {"visited": 4, "knows": {"Ammo": 2}, "won near": {"Ammo": 9}, "lost near": {"Ammo": 5}}}},
    "Vex": {"experience": 7}}}"#;

struct Desk {
    app: App,
    ctx: egui::Context,
    texts: Vec<(String, Rect)>,
}

impl Desk {
    /// Whose saves have the memory of a game that remembers `said`.
    fn new(tag: &str, said: Option<&str>) -> Desk {
        let dir = std::env::temp_dir().join(format!("fio-minds-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("maps")).unwrap();
        std::fs::write(dir.join("maps/hall.json"), HALL).unwrap();
        std::fs::write(dir.join("settings.ini"), "").unwrap();
        let root = fio_sim::assets::default_project_root();
        let registry = fio_editor::default_registry(Some(&root));
        let ed = fio_editor::Editor::open(
            &dir.join("maps/hall.json"),
            registry,
            fio_entities::EntityContext::deterministic(),
        );
        let ctx = egui::Context::default();
        qt::install_fonts(&ctx, &root, 9.0);
        qt::apply_style(&ctx);
        let mut app = headless_app(ed.unwrap(), dir.clone());
        app.egui_ctx = ctx.clone();
        if let Some(said) = said {
            let saves = saves_dir(&app.root);
            std::fs::create_dir_all(&saves).unwrap();
            let all = format!(r#"{{"version": 1, "remembered": {said}, "heat": {{}}}}"#);
            std::fs::write(saves.join("game-My Game-0011aabb-memory.json"), all).unwrap();
            std::fs::write(saves.join("game-My Game-0011aabb-slot.json"), "{}").unwrap();
        }
        app.toggle_bot_brains();
        Desk {
            app,
            ctx,
            texts: Vec::new(),
        }
    }

    fn frame(&mut self, events: Vec<Input>) {
        self.app.sync_bot_brains();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 1000.0));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        let mut out = self
            .ctx
            .clone()
            .run_ui(input, |ui| app.bot_brains_window(ui.ctx()));
        out.textures_delta.clear();
        self.texts = texts(&out.shapes);
    }

    fn has(&self, text: &str) -> bool {
        self.texts.iter().any(|t| t.0 == text)
    }

    fn click(&mut self, text: &str) {
        let at = self
            .texts
            .iter()
            .find(|t| t.0 == text)
            .unwrap_or_else(|| panic!("no {text:?} in {:?}", self.texts));
        let pos = at.1.center();
        let button = |pressed| Input::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame(vec![Input::PointerMoved(pos)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frame(vec![]);
    }
}

fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(String, Rect)> {
    fn add(s: &Shape, to: &mut Vec<(String, Rect)>) {
        match s {
            Shape::Text(t) => to.push((t.galley.text().into(), t.visual_bounding_rect())),
            Shape::Vec(all) => all.iter().for_each(|s| add(s, to)),
            _ => {}
        }
    }
    let mut all = Vec::new();
    shapes.iter().for_each(|s| add(&s.shape, &mut all));
    all
}

#[test]
fn what_a_bot_knows_is_shown_by_bot_and_as_json() {
    let mut d = Desk::new("shown", Some(SAID));
    (0..3).for_each(|_| d.frame(vec![]));
    for text in [
        "My Game",
        "As its last play left it",
        "Everyone",
        "Rook",
        "Vex",
        "1,234",
        "Experience",
        "Aggro",
        "Won and lost near",
    ] {
        assert!(d.has(text), "{text}: {:?}", d.texts);
    }
    // One of them: only what that one knows.
    d.click("Rook");
    assert!(d.has("1,234") && d.has("Visited") && d.has("Knows") && d.has("9") && !d.has("7"));
    // Its game is not open, so there is no map of it.
    assert!(d.has("Open this game to see its map here."));
    d.click("Vex");
    assert!(d.has("7") && !d.has("1,234") && !d.has("Aggro"));
    d.click("JSON");
    assert!(
        d.has("  \"experience\": 7") && !d.has("  \"experience\": 1234"),
        "{:?}",
        d.texts
    );
    d.click("Everyone");
    assert!(d.has("      \"experience\": 1234,"));
    // What is saved is all of it.
    let file = d.app.root.join("out.json");
    d.app.save_minds(&file);
    let all = fio_json::parse_bytes(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(
        Minds::read(&all),
        Minds::read(&fio_json::parse(SAID).unwrap())
    );
}

#[test]
fn there_may_be_nothing_to_show() {
    let mut d = Desk::new("none", None);
    (0..3).for_each(|_| d.frame(vec![]));
    assert!(
        d.texts
            .iter()
            .any(|t| t.0.starts_with("No game has learned")),
        "{:?}",
        d.texts
    );
    for (i, odd) in [r#""best score 12""#, "3", "[]", r#"{"minds": 1}"#]
        .into_iter()
        .enumerate()
    {
        let mut d = Desk::new(&format!("odd{i}"), Some(odd));
        (0..3).for_each(|_| d.frame(vec![]));
        assert!(
            d.texts
                .iter()
                .any(|t| t.0.starts_with("This game remembers nothing")),
            "{odd}: {:?}",
            d.texts
        );
    }
    let mut d = Desk::new(
        "empty",
        Some(
            r#"{"minds": {"": {"": 0, "maps": {"": {"": {"": -9223372036854775808}, "won": {}, "lost": {}}}}}}"#,
        ),
    );
    (0..3).for_each(|_| d.frame(vec![]));
    assert!(d.has("Everyone"));
}

#[test]
fn a_memory_is_called_by_its_game() {
    let of = |n: &str| title(Path::new(n));
    assert_eq!(
        of("/s/game-My Game-0011aabb-memory.json").as_deref(),
        Some("My Game")
    );
    assert_eq!(of("game--0011aabb-memory.json").as_deref(), Some("Game"));
    assert_eq!(of("game-My Game-0011aabb-slot.json"), None);
    assert_eq!(
        [0, -5, 999, 1000, 1_234_567].map(thousands),
        ["0", "-5", "999", "1,000", "1,234,567"]
    );
}

//! The Debug Console as drawn: frames of the panel run on a window-less
//! app with a pointer, for what a click on a toast's buttons, a link and
//! the filter column does (`editor/debug_console.py`).

use crate::{headless_app, App};
use egui::{pos2, vec2, Event, Modifiers, PointerButton, Pos2, Rect};
use fio_app::console::{Entry, ToastLevel};
use fio_app::console_text::Link;
use fio_editor::Editor;

const MAP: &str = r#"{
  "brushes": [
    {"id": "b-door", "name": "vault_door", "pos": [200, 0, 0], "size": [64, 128, 16], "is_door": true},
    {"id": "b-pad", "name": "pad", "pos": [400, 0, 0], "size": [64, 64, 64], "is_trigger": true,
     "io_connections": [{"output": "OnTrigger", "target": "vault_door", "input": "Open", "target_id": "b-door"}]}
  ],
  "things": []
}"#;

struct Panel {
    app: App,
    ctx: egui::Context,
    at: Pos2,
    time: f64,
}

impl Panel {
    fn new(tag: &str) -> Panel {
        let dir = std::env::temp_dir().join(format!("fio-console-ui-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let root = fio_sim::assets::default_project_root();
        let ed = Editor::load_doc(
            &fio_json::parse(MAP).unwrap(),
            fio_editor::default_registry(Some(&root)),
            fio_entities::EntityContext::deterministic(),
            || "2026-01-01T00:00:00".into(),
        )
        .unwrap();
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &root, 9.0);
        Panel { app: headless_app(ed, dir), ctx, at: pos2(-10.0, -10.0), time: 0.0 }
    }

    /// One frame of the panel with these events; what it asked of the
    /// platform.
    fn frame(&mut self, events: Vec<Event>) -> egui::PlatformOutput {
        self.time += 0.02;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(700.0, 500.0));
        let input = egui::RawInput { screen_rect: Some(screen), time: Some(self.time), events, ..Default::default() };
        let app = &mut self.app;
        let mut out = self.ctx.run_ui(input, |ui| app.console_panel(ui, screen.shrink(10.0)));
        out.textures_delta.clear();
        out.platform_output
    }

    fn settle(&mut self) {
        for _ in 0..4 {
            self.frame(vec![Event::PointerMoved(self.at)]);
        }
    }

    fn click(&mut self, at: Pos2) -> egui::PlatformOutput {
        self.at = at;
        self.settle();
        let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
        self.frame(vec![button(true)]);
        let out = self.frame(vec![button(false)]);
        self.settle();
        out
    }

    fn shown(&self) -> Vec<String> {
        self.app.ui.console.shown().map(Entry::plain).collect()
    }
}

#[test]
fn a_toasts_buttons_copy_an_error_and_close_the_card() {
    let mut p = Panel::new("toast");
    p.app.ui.console.toast(ToastLevel::Info, "Map saved", None);
    p.app.ui.console.toast(ToastLevel::Error, "Door jammed\nsecond line", None);
    p.settle();
    let cards = p.app.console_log.cards.clone();
    assert_eq!(cards.len(), 2);
    assert!(cards[0].3.is_none(), "only an error has a copy button");
    // Each button is on its card, the two apart, neither over the words.
    for (_, card, close, copy) in &cards {
        assert!(card.contains_rect(*close), "{card:?} {close:?}");
        if let Some(copy) = copy {
            assert!(card.contains_rect(*copy) && copy.max.x < close.min.x);
        }
    }
    let out = p.click(cards[1].3.unwrap().center());
    let copied: Vec<_> = out.commands.iter().filter_map(|c| if let egui::OutputCommand::CopyText(t) = c { Some(t.as_str()) } else { None }).collect();
    assert_eq!(copied, ["Door jammed\nsecond line"]);
    assert_eq!(p.shown().len(), 2, "copying leaves the card");
    p.click(cards[0].2.center());
    assert_eq!(p.shown(), ["Door jammed\nsecond line"]);
}

/// A card sinks into the console once it has been read, and rises while it
/// is pointed at, its close button with it.
#[test]
fn a_toast_fades_and_rises_under_the_pointer() {
    let mut p = Panel::new("fade");
    let long_ago = std::time::Instant::now() - fio_app::console_text::TOAST_FADE * 2;
    p.app.ui.console.toast_at(ToastLevel::Warning, "Old news", None, long_ago);
    p.settle();
    let (serial, card, ..) = p.app.console_log.cards[0];
    assert_eq!(p.app.ui.console.fades.amounts(serial).0, 1.0, "faded");
    p.at = card.center();
    p.settle();
    std::thread::sleep(std::time::Duration::from_secs_f32(fio_app::console_text::TOAST_TRANSITION * 2.0));
    p.settle();
    let (faint, close) = p.app.ui.console.fades.amounts(serial);
    assert_eq!((faint, close), (0.0, 1.0), "pointed at: full colour, its close button shown");
}

#[test]
fn a_wired_name_is_a_link_that_filters_by_it() {
    let mut p = Panel::new("link");
    p.app.ui.console.log("Info", "pad.OnTrigger opened 'vault_door'");
    p.app.ui.console.log("Info", "nothing of note");
    p.settle();
    let links = p.app.console_log.links.clone();
    let names: Vec<_> = links.iter().map(|(_, l)| l.clone()).collect();
    assert_eq!(names, [Link::Entity("pad".into()), Link::Entity("vault_door".into())]);
    p.click(links[1].0.center());
    assert_eq!(p.app.ui.console.entity.as_deref(), Some("vault_door"));
    assert_eq!(p.shown(), ["[Info] pad.OnTrigger opened 'vault_door'"]);
    // Again: the filter goes.
    let link = p.app.console_log.links[1].0;
    p.click(link.center());
    assert_eq!(p.app.ui.console.entity, None);
    assert_eq!(p.shown().len(), 2);
}

#[test]
fn the_filter_button_opens_the_column_and_a_box_hides_its_lines() {
    let mut p = Panel::new("filter");
    p.app.ui.console.log("IO", "Door_1.OnOpen fired");
    p.app.ui.console.log("Info", "saved");
    p.settle();
    assert!(!p.app.console_log.places.contains_key("Hide Doors") && !p.app.console_log.places.contains_key("Doors"));
    let button = p.app.console_log.places["filter"];
    p.click(button.center());
    assert!(p.app.ui.console.hide_open);
    let place = |p: &Panel, w: &str| *p.app.console_log.places.iter().find(|(k, _)| k.contains(w)).unwrap_or_else(|| panic!("no '{w}' box")).1;
    let doors = place(&p, "Doors");
    p.click(pos2(doors.min.x + 8.0, doors.center().y));
    assert!(p.app.ui.console.hide.doors);
    assert_eq!(p.shown(), ["[Info] saved"]);
    p.click(pos2(doors.min.x + 8.0, doors.center().y));
    assert_eq!(p.shown().len(), 2);
    p.click(button.center());
    assert!(!p.app.ui.console.hide_open);
}

/// The letters' picture was made anew: the log is laid out again.
#[test]
fn the_log_follows_the_letters_picture() {
    let (ctx, mut log) = (egui::Context::default(), crate::console_ui::LogCache::default());
    let mut pass = |size: f32| {
        ctx.run_ui(Default::default(), |ui| {
            log.watch_letters(ui.ctx());
            for k in 0..40 {
                let font = egui::FontId::proportional(size + k as f32 * 0.5);
                ui.fonts_mut(|f| f.layout_no_wrap("ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz".into(), font, egui::Color32::WHITE));
            }
            log.watch_letters(ui.ctx());
        })
        .textures_delta
        .clear();
        (log.letters, log.names_rev)
    };
    let mut last = pass(12.0);
    assert_eq!(last.1, 0);
    for n in 1..400 {
        let now = pass(12.0 + n as f32 * 20.0 % 300.0 + n as f32 * 0.01);
        assert_eq!(now.1 > last.1, last.0 > 0.8, "{last:?} {now:?}");
        if now.1 > 0 {
            return;
        }
        last = now;
    }
    panic!("the picture never filled: {last:?}");
}

/// Where a screenshot is, in full, and what opens it: only of what Fio says
/// itself. A path in the words of a line, which a map can write, is none.
#[test]
fn a_written_file_is_a_link() {
    let mut p = Panel::new("file");
    let path = std::path::PathBuf::from("/home/some one/Pictures/Fio/a.jpg");
    p.app.ui.console.log("Info", "Screenshot saved: /bin/evil.jpg");
    p.app.ui.console.file("Info", "Screenshot saved:", path.clone());
    p.settle();
    assert_eq!(p.shown()[1], "[Info] Screenshot saved: /home/some one/Pictures/Fio/a.jpg");
    let links: Vec<_> = p.app.console_log.links.iter().map(|(_, l)| l.clone()).collect();
    assert!(links.contains(&Link::File(path.clone())) && links.contains(&Link::Folder(path)));
    assert!(links.iter().all(|l| !format!("{l:?}").contains("evil")), "{links:?}");
}

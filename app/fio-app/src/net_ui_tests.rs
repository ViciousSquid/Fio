//! The Networking window on two window-less apps of one machine.

use super::*;
use crate::headless_app;
use egui::{pos2, Event as Input, PointerButton};
use std::time::{Duration, Instant};

struct Desk {
    app: App,
    ctx: egui::Context,
    texts: Vec<(String, Rect, Color32)>,
    copied: Option<String>,
}

impl Desk {
    fn new(tag: &str, ini: &str) -> Desk {
        let dir = std::env::temp_dir().join(format!("fio-net-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("maps")).unwrap();
        std::fs::write(dir.join("maps/hall.json"), r#"{"version": 5, "brushes": [], "things": []}"#).unwrap();
        std::fs::write(dir.join("settings.ini"), ini).unwrap();
        let root = fio_sim::assets::default_project_root();
        let ed = fio_editor::Editor::open(
            &dir.join("maps/hall.json"),
            fio_editor::default_registry(Some(&root)),
            fio_entities::EntityContext::deterministic(),
        );
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &root, 9.0);
        let mut app = headless_app(ed.unwrap(), dir);
        app.egui_ctx = ctx.clone();
        Desk { app, ctx, texts: Vec::new(), copied: None }
    }

    fn frame(&mut self, events: Vec<Input>) {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 1000.0));
        let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
        let app = &mut self.app;
        let mut out = self.ctx.clone().run_ui(input, |ui| {
            app.net_frame();
            app.networking_window(ui.ctx());
        });
        for c in out.platform_output.commands.drain(..) {
            if let egui::OutputCommand::CopyText(t) = c {
                self.copied = Some(t);
            }
        }
        out.textures_delta.clear();
        self.texts.clear();
        for s in &out.shapes {
            if let egui::Shape::Text(t) = &s.shape {
                let colour = t.galley.job.sections.first().map_or(t.fallback_color, |s| s.format.color);
                let colour = if colour == Color32::PLACEHOLDER { t.fallback_color } else { colour };
                self.texts.push((t.galley.text().into(), t.visual_bounding_rect(), colour));
            }
        }
    }

    fn at(&self, text: &str) -> Option<Rect> {
        self.texts.iter().find(|t| t.0.contains(text)).map(|t| t.1)
    }

    fn click(&mut self, text: &str) {
        // (A window's first frame only measures it.)
        self.frame(vec![]);
        self.frame(vec![]);
        let same = self.texts.iter().rev().find(|t| t.0 == text).map(|t| t.1);
        let pos = same.or(self.at(text)).unwrap_or_else(|| panic!("no {text:?} in {:?}", self.texts)).center();
        let button = |pressed| Input::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers: Default::default() };
        self.frame(vec![Input::PointerMoved(pos)]);
        self.frame(vec![button(true)]);
        self.frame(vec![button(false)]);
        self.frame(vec![]);
    }

    fn until(&mut self, what: &str, done: impl Fn(&Desk) -> bool) {
        self.until_with(None, what, done);
    }

    /// `other` goes on meanwhile: the two have to talk.
    fn until_with(&mut self, mut other: Option<&mut Desk>, what: &str, done: impl Fn(&Desk) -> bool) {
        let end = Instant::now() + Duration::from_secs(10);
        while !done(self) {
            assert!(Instant::now() < end, "{what}: {:?}", self.texts);
            std::thread::sleep(Duration::from_millis(5));
            self.frame(vec![]);
            other.iter_mut().for_each(|d| d.frame(vec![]));
        }
    }
}

/// Local, for no test asks the Internet for anything.
#[test]
fn a_friend_joins_is_listed_and_is_sent_away() {
    let (mut host, mut guest) = (Desk::new("host", "[Network]\nname = Ada\n"), Desk::new("guest", ""));
    host.app.toggle_networking();
    host.until("the first page", |d| d.at("Host a game").is_some());
    assert!(host.at("Stop hosting").is_none());
    host.click("Host a game");
    host.until("it hosts", |d| d.at("Hosting hall").is_some());
    // No code, for nothing went to the Internet; where it is, instead.
    assert!(host.at("New code").is_none() && host.app.net.shown.code.is_none());
    let port = host.app.net.shown.port;

    guest.app.open_networking(false);
    guest.app.net.join = format!("127.0.0.1:{port}");
    guest.click("Join");
    // Who they are is asked before anything is sent; no name is no answer.
    assert!(guest.at("Your character").is_some());
    guest.click("Join the game");
    guest.until("a name is asked for", |d| d.at("Type your name first").is_some());
    assert_eq!(guest.app.net_stage(), Stage::Looking);
    guest.click("Back");
    guest.click("Join");
    guest.frame(vec![Input::Text("Ben".into())]);
    guest.click(fio_app::monster_looks::CHARACTERS[1].1);
    guest.click("Join the game");
    guest.until_with(Some(&mut host), "it is in", |d| d.at("Connected with Ada: hall").is_some());
    host.until("the host sees their name", |d| d.at("Ben").is_some());
    let kept = guest.app.ui.settings.read_text();
    let kept = |section, key| get_ini(&kept, section, key).unwrap();
    let who = fio_app::monster_looks::CHARACTERS[1].0;
    assert_eq!((kept(SECTION, "name"), kept("Appearance", "character")), ("Ben".into(), who.into()));
    assert_eq!(guest.app.scene.looks[0].who(), who);
    host.until("the host sees it", |d| d.at("127.0.0.1").is_some());
    assert!(guest.at("Remove").is_none(), "only the host sends away");
    // Closed, the connection stays.
    guest.app.close_networking();
    guest.frame(vec![]);
    assert_eq!(guest.app.net_stage(), Stage::Joined);
    guest.app.toggle_networking();
    host.click("Remove");
    guest.until("it is told", |d| d.at("The host has sent you away.").is_some());
    host.click("Stop hosting");
    host.until("it has stopped", |d| d.at("Join a friend").is_some());
}

#[test]
fn joining_shows_nothing_of_hosting_and_each_code_goes_one_way() {
    let mut d = Desk::new("join", "");
    // (As it is with a code, though none is asked for here.)
    d.app.net.open = true;
    d.app.net.joining = true;
    d.app.net.shown = Shown {
        stage: Stage::Looking,
        code: Some("0MB01-R4P4D-0000A".into()),
        code_is: CodeIs::Maybe,
        ..Default::default()
    };
    d.frame(vec![]);
    d.frame(vec![]);
    let colour = |d: &Desk, t: &str| d.texts.iter().find(|x| x.0 == t).unwrap().2;
    assert_eq!(colour(&d, "0MB01-R4P4D-0000A"), CLIENT);
    let top = d.at("0MB01").unwrap().min.y;
    assert!(top < d.at("Connect").unwrap().min.y && d.at("Host a game").is_none() && d.at("Port").is_none());
    d.click("Copy");
    assert_eq!(d.copied.as_deref(), Some("0MB01-R4P4D-0000A"));
    // A CLIENT's code is none to join by, nor a HOST's one to let in.
    let at = "203.0.113.48:39750".parse().unwrap();
    d.app.net.join = code::encode(at, 0);
    d.click("Connect");
    assert!(d.at("That is a CLIENT's code").is_some());

    d.app.net.shown = Shown {
        stage: Stage::Host,
        internet: true,
        code: Some("0MB01-R4P4D-1111B".into()),
        code_is: CodeIs::Open,
        ..Default::default()
    };
    d.app.net.wrong.clear();
    d.frame(vec![]);
    d.frame(vec![]);
    assert_eq!(colour(&d, "0MB01-R4P4D-1111B"), HOST);
    d.app.net.add = code::encode(at, 5);
    d.click("Let in");
    assert!(d.at("That is a HOST's code").is_some());
}

/// The button of a game that hosts says where, and that is kept.
#[test]
fn a_game_s_button_says_where_it_hosts() {
    let mut d = Desk::new("place", "");
    d.app.net_settings();
    assert!(!d.app.net.internet);
    for on in [true, false, true] {
        d.app.set_net_internet(on);
        let ini = d.app.ui.settings.read_text();
        assert_eq!(get_ini(&ini, SECTION, "internet").as_deref(), Some(if on { "True" } else { "False" }));
    }
    d.app.net_wish(Wish::Window);
    assert!(d.app.net.open);
}

//! Tools > Networking: play with other machines. Join a friend by their code
//! or an address, host and hand out a code, see who is connected, let them
//! in and send them away. After MiniWind's `game/ui/multiplayer.py`, whose
//! steps these are; the connection is `fio_net`'s.
//!
//! A game opens it too, by its player's press of a button whose `option` is
//! `host`, `join` or `networking` (`player_options.rs`). A package's is asked
//! about first: it may use the network when whoever plays it says so.
//!
//! Whoever joins is asked first who they are: their name and character.
//!
//! What is the HOST's is orange, and what is the CLIENT's green, everywhere.

use crate::qt::{self, ShowDialog};
use crate::windows_ui::{button, note, sid};
use crate::App;
use egui::{vec2, Align2, Color32, FontId, Rect, RichText, Sense, Ui};
use fio_app::settings::{get_ini, parse_bool, Form};
use fio_net::code::{self, Way};
use fio_net::{CodeIs, Do, Event, Machine, Net, Shown, Stage};

const W: f32 = 600.0;
const ROW_H: f32 = 26.0;
/// The HOST's colour, Fio's orange; and the CLIENT's.
const HOST: Color32 = Color32::from_rgb(240, 128, 0);
const CLIENT: Color32 = Color32::from_rgb(120, 200, 80);
const WAITS: Color32 = Color32::from_rgb(0xFF, 0xD5, 0x4F);
const WRONG: Color32 = Color32::from_rgb(0xE5, 0x73, 0x73);
const SECTION: &str = "Network";

/// What a button of a game asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Wish {
    /// The window as Tools has it.
    Window,
    /// Host, on the own network or over the Internet.
    Host,
    Join,
}

/// Who joins, asked before they do.
struct Who {
    /// Where to.
    way: Way,
    form: Form,
    pictures: crate::settings_ui::Pictures,
    /// Their name is to be typed into at once.
    fresh: bool,
}

#[derive(Default)]
pub(crate) struct NetWin {
    pub open: bool,
    /// Made when it is first needed: until then nothing is sent, and no port
    /// is open.
    pub net: Option<Net>,
    pub shown: Shown,
    /// Only joining is shown: JOIN of a game's menu was pressed.
    joining: bool,
    read: bool,
    pub internet: bool,
    router: bool,
    name: String,
    port: String,
    join: String,
    add: String,
    wrong: String,
    more: bool,
    who: Option<Who>,
    /// What a package's player pressed, until they allow it the network.
    pub asks: Option<Wish>,
    always: bool,
    /// The package allowed for this run of Fio.
    allowed: Option<std::path::PathBuf>,
    /// Whether all have the same map (`net_same.rs`).
    pub same: crate::net_same::NetSame,
    /// The match they are in (`net_play.rs`).
    pub play: Box<crate::net_play::NetPlay>,
}

fn field(ui: &mut Ui, text: &mut String, hint: &str, wide: f32) -> egui::Response {
    let edit = egui::TextEdit::singleline(text).hint_text(hint).desired_width(wide).margin(vec2(8.0, 6.0));
    ui.add(edit)
}

fn head(ui: &mut Ui, text: &str) {
    crate::props_ui::section(ui, text);
}

fn fold(ui: &mut Ui, open: &mut bool, text: &str) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    let c = r.left_center() + vec2(5.0, 0.0);
    let turn = |x: f32, y: f32| c + if *open { vec2(-y, x) } else { vec2(x, y) };
    let points = vec![turn(-2.5, -4.5), turn(-2.5, 4.5), turn(3.5, 0.0)];
    ui.painter().add(egui::Shape::convex_polygon(points, qt::p().dim, egui::Stroke::NONE));
    cell(ui, r.with_min_x(r.min.x + 18.0), text, qt::p().dim);
    if resp.clicked() {
        *open = !*open;
    }
}

fn cell(ui: &Ui, r: Rect, text: &str, colour: Color32) {
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    p.text(r.left_center(), Align2::LEFT_CENTER, text, qt::font(ui), colour);
}

/// Red, and lit as Play's own Stop is.
fn stop_button(ui: &mut Ui, text: &str) -> egui::Response {
    let f = qt::bold(ui);
    let (r, resp) = ui.allocate_exact_size(vec2(qt::text_width(ui, text, &f) + 28.0, 28.0), Sense::click());
    crate::ui::toolbar::lit_back(ui, r, resp.id, &resp, crate::ui::toolbar::STOP_RED, 0.0);
    ui.painter().text(r.center(), Align2::CENTER_CENTER, text, f, Color32::WHITE);
    resp
}

/// How good the connection is: there and back, and what of it is lost.
fn line_of(ping: Option<u32>, lost: Option<u8>) -> String {
    let ping = ping.map_or("\u{2013}".into(), |p| format!("{p} ms"));
    match lost {
        Some(n) if n > 0 => format!("{ping}, {n} % lost"),
        _ => ping,
    }
}

/// The machines, and which of them is to go.
fn machines(ui: &mut Ui, all: &[Machine], play: &crate::net_play::NetPlay, may_remove: bool) -> Option<u8> {
    const COLS: [Option<f32>; 5] = [None, Some(130.0), Some(150.0), Some(110.0), Some(74.0)];
    let (q, mut goes) = (qt::p(), None);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    for (c, t) in qt::columns(r.shrink2(vec2(8.0, 0.0)), &COLS, 8.0).into_iter().zip(["Name", "Status", "Address", "Ping", ""]) {
        cell(ui, c, t, q.note);
    }
    for (i, m) in all.iter().enumerate() {
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
        let back = if resp.hovered() { q.field_hover } else { q.card };
        ui.painter().rect_filled(r.shrink2(vec2(0.0, 1.0)), 0.0, back);
        let c = qt::columns(r.shrink2(vec2(8.0, 0.0)), &COLS, 8.0);
        let who = format!("{}{}", m.name, if m.you { "  (you)" } else { "" });
        cell(ui, c[0], &who, q.text);
        let light = Rect::from_center_size(c[1].left_center() + vec2(4.0, 0.0), vec2(8.0, 8.0));
        let colour = if m.waits { WAITS } else { CLIENT };
        ui.painter().circle_filled(light.center(), 4.0, colour);
        let status = if m.waits { "Let in, not here yet" } else if m.host { "HOST" } else { "Connected" };
        cell(ui, c[1].with_min_x(c[1].min.x + 16.0), status, if m.host { HOST } else { q.text });
        let address = match m.address.as_str() {
            _ if m.you => "this machine",
            "" => "\u{2013}",
            a => a,
        };
        cell(ui, c[2], address, q.dim);
        cell(ui, c[3], &line_of(m.ping, play.lost(m.id, m.host)), q.dim);
        if may_remove && !m.you && qt::button(ui, c[4].shrink2(vec2(0.0, 2.0)), sid(("net-remove", i)), "Remove", false).clicked() {
            goes = Some(m.id);
        }
    }
    goes
}

/// A line with every HOST and CLIENT in it in their colours.
fn told(ui: &mut Ui, text: &str) {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = ui.available_width();
    for (i, word) in text.split(' ').enumerate() {
        let colour = match word.trim_end_matches([',', '.', ':', '\'']) {
            w if w.starts_with("HOST") => Some(HOST),
            w if w.starts_with("CLIENT") => Some(CLIENT),
            _ => None,
        };
        let font = if colour.is_some() { qt::bold(ui) } else { qt::font(ui) };
        let look = |c| egui::TextFormat::simple(font.clone(), c);
        job.append(if i > 0 { " " } else { "" }, 0.0, look(qt::p().text));
        job.append(word, 0.0, look(colour.unwrap_or(qt::p().text)));
    }
    ui.label(job);
}

/// A code, large, in the colour of whose it is; and its button to copy it.
fn code_box(ui: &mut Ui, code: Option<&str>, colour: Color32, room: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width() - room, 42.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, qt::p().field);
    ui.painter().rect_filled(r.with_max_x(r.min.x + 4.0), 0.0, colour);
    let (text, size) = code.map_or(("\u{2026}", 24.0), |c| (c, 24.0));
    ui.painter().text(r.center(), Align2::CENTER_CENTER, text, FontId::monospace(size), colour);
    if button(ui, "Copy", true).clicked() {
        if let Some(c) = code {
            ui.ctx().copy_text(c.into());
        }
    }
}

/// How good the code is, and in which colour that is told.
fn says(shown: &Shown) -> (&'static str, Color32) {
    let dim = qt::p().dim;
    match shown.code_is {
        CodeIs::None => ("", dim),
        CodeIs::Finding => ("Asking your router to open the way\u{2026}", WAITS),
        CodeIs::Open => ("Your router opened the way: friends can join with this code from anywhere.", CLIENT),
        CodeIs::Maybe if shown.stage == Stage::Host => {
            ("Your router did not open the way. If the code does not bring a friend in, let them in below.", WAITS)
        }
        CodeIs::Maybe => ("", dim),
        CodeIs::NoInternet => ("No answer from the Internet, so there is no code. Your own network works.", WRONG),
    }
}

fn typed(ui: &Ui, field: &egui::Response) -> bool {
    field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

impl App {
    fn net_settings(&mut self) {
        if std::mem::replace(&mut self.net.read, true) {
            return;
        }
        let ini = self.ui.settings.read_text();
        let on = |key: &str, or| get_ini(&ini, SECTION, key).and_then(|v| parse_bool(&v)).unwrap_or(or);
        self.net.internet = on("internet", false);
        self.net.router = on("router", true);
        self.net.name = get_ini(&ini, SECTION, "name").unwrap_or_default();
        self.net.port = get_ini(&ini, SECTION, "port").unwrap_or_default();
    }

    pub(crate) fn save_net(&mut self, key: &str, value: &str) {
        if let Err(e) = self.ui.settings.save_key(SECTION, key, value) {
            self.ui.status = format!("Could not save the settings: {e}");
        }
    }

    /// Hosting is for the Internet from now on, or for the own network.
    pub(crate) fn set_net_internet(&mut self, on: bool) {
        self.net_settings();
        self.net.internet = on;
        self.save_net("internet", if on { "True" } else { "False" });
    }

    pub(crate) fn net_act(&mut self, what: Do) {
        let version = fio_app::user_paths::version();
        let version = version.trim_start_matches("version ");
        let version = format!("{version} (match {})", fio_sim::together::WRITTEN);
        self.net.net.get_or_insert_with(|| Net::new(&version)).act(what);
        self.request_redraw();
    }

    /// Who this is, and what is played here.
    fn net_introduce(&mut self) {
        let game = match (&self.package, &self.ed.path) {
            (Some(p), _) => p.title.clone(),
            (None, Some(map)) => map.file_stem().map_or(String::new(), |n| n.to_string_lossy().into()),
            _ => String::new(),
        };
        self.net_act(Do::Name(self.net.name.clone()));
        self.net_act(Do::Playing(game));
    }

    /// What the variations of a map are thrown from (`fio_sim::variations`):
    /// the same for all who are together, else another each time. The map as
    /// it was made where each Play is to be as the last.
    pub(crate) fn play_roll(&self) -> Option<u64> {
        match self.dice.seeding {
            fio_dice::Seeding::Same => return None,
            fio_dice::Seeding::Fixed(seed) => return Some(seed),
            fio_dice::Seeding::Fresh => {}
        }
        let with = self.net.net.as_ref().map(|n| n.shown());
        match with.filter(|s| matches!(s.stage, Stage::Host | Stage::Joined)) {
            Some(s) => Some(s.roll.into()),
            None => Some(fio_dice::fresh_seed()),
        }
    }

    /// What it is at now, not a frame ago.
    pub(crate) fn net_stage(&self) -> Stage {
        self.net.net.as_ref().map_or(Stage::Off, |n| n.shown().stage)
    }

    /// Whether somebody else's game is played here.
    pub(crate) fn joined(&self) -> bool {
        self.net_stage() == Stage::Joined
    }

    pub(crate) fn toggle_networking(&mut self) {
        if self.net.open {
            return self.close_networking();
        }
        self.open_networking(false);
    }

    fn open_networking(&mut self, joining: bool) {
        self.net_settings();
        (self.net.open, self.net.joining) = (true, joining);
        self.net.wrong.clear();
        self.net_introduce();
        if matches!(self.net_stage(), Stage::Off | Stage::Looking) {
            // (A look goes no further than this network; the code of one who
            // joins needs its address on the Internet.)
            self.net_act(Do::Look { code: joining });
        }
        if self.playing() {
            // The mouse and the keys are the window's.
            self.keys.clear();
            self.grab(false);
            self.want_grab = false;
        }
    }

    /// The window goes; who hosts or is connected stays so.
    pub(crate) fn close_networking(&mut self) {
        (self.net.open, self.net.who) = (false, None);
        if matches!(self.net_stage(), Stage::Off | Stage::Looking) {
            self.net_act(Do::Leave);
        }
        if self.playing() && self.pause.is_none() && !self.ui.console_overlay {
            self.want_grab = true;
        }
        self.request_redraw();
    }

    /// Whether what is typed goes to a panel of Fio's over the game.
    pub(crate) fn typing_over_play(&self) -> bool {
        self.ui.console_overlay || (self.playing() && (self.net.open || self.net.asks.is_some()))
    }

    fn host_game(&mut self) {
        let port = self.net.port.trim();
        let port = match port.parse::<u16>() {
            _ if port.is_empty() => None,
            Ok(p) if p > 0 => Some(p),
            _ => {
                self.net.wrong = format!("'{port}' is no port: it is a number up to 65535.");
                return;
            }
        };
        let (internet, router) = (self.net.internet, self.net.router);
        self.net_introduce();
        self.net_act(Do::Host { internet, router, port });
    }

    /// A button of a game was pressed, by whoever plays it.
    pub(crate) fn net_wish(&mut self, wish: Wish) {
        self.net_settings();
        let path = self.package.as_ref().map(|p| p.path.clone());
        if path.is_some() && self.net.allowed != path && !self.net_always(false) {
            self.net.asks = Some(wish);
            self.keys.clear();
            self.grab(false);
            self.want_grab = false;
            return self.request_redraw();
        }
        self.net_grant(wish);
    }

    fn net_grant(&mut self, wish: Wish) {
        let free = matches!(self.net_stage(), Stage::Off | Stage::Looking);
        self.open_networking(wish == Wish::Join);
        if wish == Wish::Host && free {
            self.host_game();
        }
    }

    /// Whether the package is one always allowed; `add`: from now on. It is
    /// known by what is in it, for a name can be anybody's.
    fn net_always(&mut self, add: bool) -> bool {
        let Some(bytes) = self.package.as_ref().and_then(|p| std::fs::read(&p.path).ok()) else {
            return false;
        };
        let listed = get_ini(&self.ui.settings.read_text(), SECTION, "allowed").unwrap_or_default();
        if listed.is_empty() && !add {
            return false;
        }
        let mark = fio_format::sha256::sha256_hex(&bytes)[..32].to_string();
        if listed.split(' ').any(|l| l == mark) {
            return true;
        }
        if add {
            self.save_net("allowed", format!("{listed} {mark}").trim());
        }
        add
    }

    /// Once a frame: what came over the network since.
    pub(crate) fn net_frame(&mut self) {
        let Some(net) = &self.net.net else { return };
        let (events, shown): (Vec<_>, _) = (net.events().collect(), net.shown());
        let was = std::mem::replace(&mut self.net.shown, shown);
        let name = |of: &Shown, id: u8| {
            let m = of.machines.iter().find(|m| m.id == id);
            m.map_or("A friend".to_string(), |m| m.name.clone())
        };
        for e in events {
            let line = match e {
                Event::Came(id) => format!("{} is here", name(&self.net.shown, id)),
                Event::Went(id) => format!("{} has left", name(&was, id)),
                Event::In(_) => "Connected with the host".into(),
                Event::Over(why) | Event::Refused(why) => why,
                Event::Message(from, bytes) => {
                    self.net_play_said(from, &bytes);
                    continue;
                }
                Event::Quick(from, packet) => {
                    self.net.play.hears(from, packet);
                    continue;
                }
                Event::Wanted => {
                    self.net_wanted();
                    continue;
                }
                Event::Asked(n, this) => {
                    self.net_asked(n, this);
                    continue;
                }
                Event::All(same) => {
                    self.net_all(same);
                    continue;
                }
            };
            self.net_line(line);
        }
        self.net_same_frame();
        self.net_play_frame();
        if self.net.shown.stage != Stage::Off {
            // (Somebody may come while nothing else moves.)
            self.egui_ctx.request_repaint_after(std::time::Duration::from_millis(200));
        }
    }

    pub(crate) fn networking_window(&mut self, ctx: &egui::Context) {
        if self.net.asks.is_some() {
            return self.network_question(ctx);
        }
        if !self.net.open {
            return;
        }
        let size = vec2(W, 520.0);
        let at = if self.kiosk.on && self.playing() {
            ctx.content_rect().center() - size * 0.5
        } else {
            self.beside_3d(ctx, size)
        };
        let (mut open, mut wants) = (true, Vec::new());
        let (win, root) = (&mut self.net, &self.root);
        egui::Window::new("Networking")
            .open(&mut open)
            .default_pos(at)
            .resizable(false)
            .collapsible(false)
            .show_dialog(ctx, |ui| {
                ui.set_width(W);
                match win.shown.stage {
                    Stage::Host => win.hosting(ui, &mut wants),
                    Stage::Joined => win.joined(ui, &mut wants),
                    Stage::Knocking => win.join_page(ui, &mut wants),
                    _ if win.who.is_some() => win.who_page(ui, root, &mut wants),
                    _ if win.joining => win.join_page(ui, &mut wants),
                    _ => win.start(ui, &mut wants),
                }
                let trouble = if win.wrong.is_empty() { &win.shown.trouble } else { &win.wrong };
                if !trouble.is_empty() {
                    ui.add_space(6.0);
                    ui.add(egui::Label::new(RichText::new(trouble).color(WRONG)).wrap());
                }
            });
        for want in wants {
            self.net.wrong.clear();
            match want {
                Want::Join(way) => {
                    let form = self.ui.settings.form();
                    self.net.who = Some(Who { way, form, pictures: Default::default(), fresh: true });
                }
                Want::In => self.join_as(),
                Want::Do(what) => self.net_act(what),
                Want::Host => self.host_game(),
                Want::Internet(on) => self.set_net_internet(on),
                Want::Name => {
                    let name = self.net.name.trim().to_string();
                    self.save_net("name", &name);
                    self.net_act(Do::Name(name));
                }
                Want::Port => {
                    let port = self.net.port.trim().to_string();
                    self.save_net("port", &port);
                }
                Want::Router => {
                    let on = if self.net.router { "True" } else { "False" };
                    self.save_net("router", on);
                }
                Want::Look => {
                    self.net_act(Do::Leave);
                    self.net_act(Do::Look { code: self.net.joining });
                }
                Want::Close => open = false,
            }
        }
        if !open {
            self.close_networking();
        }
    }

    /// Who joins has said who they are: that is kept, and they knock.
    fn join_as(&mut self) {
        let name = self.net.name.trim().to_string();
        if name.is_empty() {
            self.net.wrong = "Type your name first: the others see it.".into();
            return;
        }
        let Some(who) = self.net.who.take() else { return };
        self.save_net("name", &name);
        for key in fio_app::monster_looks::Look::keys(0) {
            if let Err(e) = self.ui.settings.save_key("Appearance", key, who.form.get("Appearance", key)) {
                self.ui.status = format!("Could not save the settings: {e}");
            }
        }
        self.scene.looks = self.player_looks();
        self.net_act(Do::Name(name));
        self.net_act(Do::Join(who.way));
    }

    /// A package may not use the network until whoever plays it says so.
    fn network_question(&mut self, ctx: &egui::Context) {
        let Some(wish) = self.net.asks else { return };
        let Some(game) = self.package.as_ref().map(|p| p.title.clone()) else {
            self.net.asks = None;
            return;
        };
        let (always, mut answer) = (&mut self.net.always, None);
        egui::Window::new("Use the network?")
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .resizable(false)
            .collapsible(false)
            .show_dialog(ctx, |ui| {
                ui.set_width(440.0);
                ui.label(RichText::new(format!("{game} would like to play with other machines.")).strong());
                ui.add_space(4.0);
                note(
                    ui,
                    "Fio makes the connection and hands out the friend code. The game never sees an address, and \
                     reaches nobody whom you have not let in.",
                );
                ui.add_space(8.0);
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
                qt::check(ui, r, sid("net-always"), always, "Always allow this game");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if button(ui, "Allow", true).clicked() {
                        answer = Some(true);
                    }
                    if button(ui, "Not now", false).clicked() {
                        answer = Some(false);
                    }
                });
            });
        if let Some(yes) = answer {
            self.answer_network(yes.then_some(wish));
        }
    }

    pub(crate) fn answer_network(&mut self, wish: Option<Wish>) {
        self.net.asks = None;
        match wish {
            Some(wish) => {
                self.net.allowed = self.package.as_ref().map(|p| p.path.clone());
                if self.net.always {
                    self.net_always(true);
                }
                self.net_grant(wish);
            }
            None => self.want_grab = self.playing(),
        }
        self.request_redraw();
    }
}

/// What was pressed in the window.
enum Want {
    Do(Do),
    /// To join there: who they are is asked first.
    Join(Way),
    /// They have said who they are.
    In,
    Host,
    Internet(bool),
    Name,
    Port,
    Router,
    /// Give up joining, and look about again.
    Look,
    Close,
}

impl NetWin {
    /// They were another renderer's.
    pub(crate) fn forget_pictures(&mut self) {
        if let Some(who) = &mut self.who {
            who.pictures = Default::default();
        }
    }

    /// Before joining: their name and their character.
    fn who_page(&mut self, ui: &mut Ui, root: &std::path::Path, wants: &mut Vec<Want>) {
        let Some(who) = &mut self.who else { return };
        head(ui, "Your name");
        let f = field(ui, &mut self.name, "The others see it", 260.0);
        if std::mem::take(&mut who.fresh) {
            f.request_focus();
        }
        let mut goes = typed(ui, &f);
        head(ui, "Your character");
        let high = crate::settings_ui::CHARACTERS_H;
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), high), Sense::hover());
        let mut rows = qt::Rows::new(r, 6.0);
        crate::settings_ui::characters(ui, &mut rows, &mut who.form, 0, &mut who.pictures, root);
        ui.add_space(6.0);
        note(ui, "In a match with teams everybody wears their team's colour.");
        ui.add_space(8.0);
        let mut back = false;
        ui.horizontal(|ui| {
            goes |= button(ui, "Join the game", true).clicked();
            back = button(ui, "Back", false).clicked();
        });
        if goes {
            wants.push(Want::In);
        } else if back {
            self.who = None;
            wants.push(Want::Name);
        }
    }

    fn ask_join(&mut self, wants: &mut Vec<Want>) {
        match code::read(&self.join) {
            Ok(Way::Code { invitation: 0, .. }) => {
                self.wrong = "That is a CLIENT's code. Ask the HOST for theirs.".into();
            }
            Ok(way) => wants.push(Want::Join(way)),
            Err(why) => self.wrong = why,
        }
    }

    fn found(&self, ui: &mut Ui, wants: &mut Vec<Want>) {
        head(ui, "Games on this network");
        if self.shown.found.is_empty() {
            note(ui, "None found yet. This looks again every two seconds.");
        }
        for f in &self.shown.found {
            let q = qt::p();
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
            let back = if resp.hovered() { q.field_hover } else { q.card };
            ui.painter().rect_filled(r.shrink2(vec2(0.0, 1.0)), 0.0, back);
            let c = qt::columns(r.shrink2(vec2(8.0, 0.0)), &[None, Some(150.0), Some(90.0), Some(150.0)], 8.0);
            cell(ui, c[0], &f.name, HOST);
            cell(ui, c[1], &f.game, q.dim);
            cell(ui, c[2], &format!("{} of {}", f.players.0, f.players.1), q.dim);
            cell(ui, c[3], &f.address, q.dim);
            if resp.on_hover_text("Click to join").clicked() {
                wants.extend(code::read(&f.address).map(Want::Join));
            }
        }
    }

    fn start(&mut self, ui: &mut Ui, wants: &mut Vec<Want>) {
        head(ui, "Join a friend");
        ui.horizontal(|ui| {
            let f = field(ui, &mut self.join, "The HOST's code (7K2QD-M4XA9-0RT3V) or address (192.168.1.20)", W - 90.0);
            if button(ui, "Join", true).clicked() || typed(ui, &f) {
                self.ask_join(wants);
            }
        });
        self.found(ui, wants);
        head(ui, "Host a game");
        ui.horizontal(|ui| {
            ui.label("Your name");
            if field(ui, &mut self.name, "Player", 160.0).lost_focus() {
                wants.push(Want::Name);
            }
            for (internet, text, tip) in [
                (false, "Local", "For machines on your own network: they need no code"),
                (true, "Internet", "For friends anywhere: you get a code to give them"),
            ] {
                let (r, _) = ui.allocate_exact_size(vec2(84.0, 28.0), Sense::hover());
                let b = qt::button(ui, r, sid(("net-place", text)), text, self.internet == internet);
                if b.on_hover_text(tip).clicked() {
                    wants.push(Want::Internet(internet));
                }
            }
            if button(ui, "Host a game", true).clicked() {
                wants.extend([Want::Name, Want::Host]);
            }
        });
        ui.add_space(6.0);
        fold(ui, &mut self.more, "More options");
        if self.more {
            ui.horizontal(|ui| {
                ui.add_space(18.0);
                ui.label("Port");
                if field(ui, &mut self.port, &code::PORT.to_string(), 70.0).lost_focus() {
                    wants.push(Want::Port);
                }
                let (r, _) = ui.allocate_exact_size(vec2(330.0, 26.0), Sense::hover());
                if qt::check(ui, r, sid("net-router"), &mut self.router, "Ask my router to open it (UPnP)").clicked() {
                    wants.push(Want::Router);
                }
            });
        }
        ui.add_space(8.0);
        note(ui, "A code holds the Internet address of who gives it: share yours only with friends.");
    }

    /// Joining, and nothing of hosting.
    fn join_page(&mut self, ui: &mut Ui, wants: &mut Vec<Want>) {
        let knocking = self.shown.stage == Stage::Knocking;
        if self.shown.code_is != CodeIs::None {
            head(ui, "Your code");
            ui.horizontal(|ui| code_box(ui, self.shown.code.as_deref(), CLIENT, 80.0));
            let (text, colour) = says(&self.shown);
            if !text.is_empty() && self.shown.code_is == CodeIs::NoInternet {
                ui.colored_label(colour, text);
            }
            told(ui, "The CLIENT (you) communicates this code to the HOST.");
        }
        head(ui, "The host's code");
        ui.horizontal(|ui| {
            let room = W - 110.0;
            ui.visuals_mut().override_text_color = Some(HOST);
            let f = field(ui, &mut self.join, "7K2QD-M4XA9-0RT3V, or an address", room);
            ui.visuals_mut().override_text_color = None;
            if !knocking && (button(ui, "Connect", true).clicked() || typed(ui, &f)) {
                self.ask_join(wants);
            }
            if knocking && button(ui, "Stop", false).clicked() {
                wants.push(Want::Look);
            }
        });
        if knocking {
            ui.colored_label(WAITS, "Knocking\u{2026}");
            told(ui, "Not in yet? The HOST types the CLIENT's code above into their own Networking window.");
        } else {
            told(ui, "The HOST communicates their code to the CLIENT. Type it here.");
            self.found(ui, wants);
        }
        ui.add_space(10.0);
        if button(ui, "Back", false).clicked() {
            if knocking {
                wants.push(Want::Do(Do::Leave));
            }
            wants.push(Want::Close);
        }
    }

    fn hosting(&mut self, ui: &mut Ui, wants: &mut Vec<Want>) {
        let title = format!("Hosting {}", self.shown.game);
        ui.label(RichText::new(title).strong().size(17.0));
        if self.shown.internet {
            head(ui, "Your code");
            ui.horizontal(|ui| {
                code_box(ui, self.shown.code.as_deref(), HOST, 190.0);
                let new = button(ui, "New code", false);
                if new.on_hover_text("The old one stops working; whoever is connected stays").clicked() {
                    wants.push(Want::Do(Do::NewCode));
                }
            });
            told(ui, "The HOST (you) communicates this code to the CLIENT, who presses JOIN and types it.");
            let (text, colour) = says(&self.shown);
            ui.add(egui::Label::new(RichText::new(text).color(colour)).wrap());
        } else {
            told(ui, "Each CLIENT on your own network finds this game by itself. Or they type the HOST's address:");
            ui.label(RichText::new(&self.shown.local).font(FontId::monospace(19.0)).color(HOST));
        }
        head(ui, "Connected machines");
        if let Some(id) = machines(ui, &self.shown.machines, &self.play, true) {
            wants.push(Want::Do(Do::Remove(id)));
        }
        if self.shown.internet {
            head(ui, "Let a friend in");
            ui.horizontal(|ui| {
                ui.visuals_mut().override_text_color = Some(CLIENT);
                let f = field(ui, &mut self.add, "The CLIENT's code, or an address", W - 100.0);
                ui.visuals_mut().override_text_color = None;
                if button(ui, "Let in", true).clicked() || typed(ui, &f) {
                    match code::read(&self.add) {
                        Ok(Way::Code { invitation, .. }) if invitation != 0 => {
                            self.wrong = "That is a HOST's code. Ask the CLIENT for theirs.".into();
                        }
                        Ok(way) => {
                            self.add.clear();
                            wants.push(Want::Do(Do::LetIn(way)));
                        }
                        Err(why) => self.wrong = why,
                    }
                }
            });
            told(ui, "Only if the code above does not bring them in: the CLIENT communicates their code to the HOST.");
        }
        self.foot(ui, true, wants);
    }

    fn joined(&mut self, ui: &mut Ui, wants: &mut Vec<Want>) {
        let host = self.shown.machines.iter().find(|m| m.host).map_or("the host", |m| &m.name);
        let title = format!("Connected with {host}: {}", self.shown.game);
        ui.label(RichText::new(title).strong().size(17.0));
        head(ui, "Connected machines");
        machines(ui, &self.shown.machines, &self.play, false);
        self.foot(ui, false, wants);
    }

    fn foot(&mut self, ui: &mut Ui, host: bool, wants: &mut Vec<Want>) {
        ui.add_space(8.0);
        note(
            ui,
            if host {
                "Continue, and play: everybody who is connected is in your match. Who comes later is let in while it goes on."
            } else {
                "The host begins the match, and you are in it. Your own map is as it was afterwards."
            },
        );
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let stop = if host { stop_button(ui, "Stop hosting") } else { button(ui, "Leave", false) };
            if stop.clicked() {
                wants.push(Want::Look);
            }
            if button(ui, "Continue", true).on_hover_text("Close this window; the connection stays").clicked() {
                wants.push(Want::Close);
            }
            let n = self.shown.machines.iter().filter(|m| !m.waits).count();
            ui.label(RichText::new(format!("{n} of {} machines", fio_net::MOST)).color(qt::p().note));
        });
    }
}

#[cfg(test)]
#[path = "net_ui_tests.rs"]
mod tests;

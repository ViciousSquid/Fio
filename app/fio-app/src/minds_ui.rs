//! Bot Brains, the console's `botbrains`: what the characters of a game have learned
//! (`fio_app::minds`), as its code had Fio remember it. Of the game that is
//! open while it plays, else from its memory file as the last play left it;
//! those of other games can be chosen too. A closed window reads nothing.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, Id, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui,
};
use fio_app::minds::{Mind, Minds, Page, Plan};
use fio_app::user_paths::persistence_dir;

use crate::guest_map::Guest;
use crate::loading::Source;
use crate::persistence::REMEMBERED;
use crate::qt::{self, ShowDialog, PALETTE};
use crate::App;

/// How often it is looked at anew.
const REFRESH: Duration = Duration::from_millis(1000);
const SIZE: egui::Vec2 = vec2(1080.0, 700.0);

/// Three hues that are told apart by those who see fewer colours too.
const BLUE: Color32 = Color32::from_rgb(0x33, 0x8c, 0xed);
const WON: Color32 = Color32::from_rgb(0x00, 0xa8, 0x88);
const LOST: Color32 = Color32::from_rgb(0xe7, 0x66, 0x24);

/// A game's memory: its file, and what to call it.
type Game = (PathBuf, String);

#[derive(Default)]
pub(crate) struct BotBrains {
    pub(crate) open: bool,
    games: Vec<Game>,
    /// The file shown; `None`: that of the open game, or the first.
    game: Option<PathBuf>,
    /// Whom; `None`: all of them.
    who: Option<String>,
    map: Option<String>,
    tab: usize,
    at: Option<Instant>,
    /// It is from the Play that runs.
    live: bool,
    minds: Option<Minds>,
    /// What `minds` is from, and that as JSON, for people.
    said: Option<Arc<str>>,
    json: String,
    /// The plan of which game's map, if there is one.
    plan: Option<(PathBuf, String, Option<Plan>)>,
}

/// `game-Multiplayer-1a2b3c4d/<its memory>`: Multiplayer.
fn title(file: &Path) -> Option<String> {
    let name = file.parent()?.file_name()?.to_str()?;
    let name = name.strip_prefix("game-")?;
    let title = name.rsplit_once('-').map_or(name, |n| n.0);
    Some(if title.is_empty() {
        "Game".into()
    } else {
        title.into()
    })
}

/// The memories of the games in `dir` (`persistence.rs`).
fn memories(dir: &Path) -> Vec<Game> {
    let files = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|f| f.path().join(format!("{REMEMBERED}.json")))
        .filter(|f| f.is_file());
    let mut all: Vec<Game> = files
        .filter_map(|f| Some((f.clone(), title(&f)?)))
        .collect();
    all.sort_by(|a, b| (&a.1, &a.0).cmp(&(&b.1, &b.0)));
    all
}

impl App {
    pub(crate) fn toggle_bot_brains(&mut self) {
        self.brains.open = !self.brains.open;
        self.brains.at = None;
        self.request_redraw();
    }

    /// Where the World is home: what is known by now, for the open window.
    pub(crate) fn sync_bot_brains(&mut self) {
        if !self.brains.open || self.brains.at.is_some_and(|t| t.elapsed() < REFRESH) {
            return;
        }
        let own = self.memory_file();
        let now = self.world_name();
        let mut games = memories(&persistence_dir(&self.root));
        // (One that is played for the first time has no file yet.)
        if let Some(own) = own.as_ref().filter(|o| !games.iter().any(|g| g.0 == **o)) {
            games.insert(0, (own.clone(), title(own).unwrap_or_default()));
        }
        let b = &mut self.brains;
        b.at = Some(Instant::now());
        b.games = games;
        b.game = b.game.take().filter(|f| b.games.iter().any(|g| g.0 == *f));
        let file = b
            .game
            .clone()
            .or(own.clone())
            .or(b.games.first().map(|g| g.0.clone()));
        let playing = self
            .session
            .as_ref()
            .filter(|_| own.is_some() && file == own);
        b.live = playing.is_some();
        let said: Option<Arc<str>> = match playing {
            Some(s) => Some(s.game_memory().clone()),
            None => file
                .as_deref()
                .and_then(crate::persistence::said_in)
                .map(|v| fio_json::dumps_compact(&v).into()),
        };
        if b.said != said {
            let all = said.as_deref().and_then(|s| fio_json::parse(s).ok());
            b.minds = all.as_ref().and_then(Minds::read);
            b.json = all
                .map(|a| fio_json::dumps_indent(&a, 2))
                .unwrap_or_default();
            b.said = said;
        }
        let maps = b.minds.as_ref().map(Minds::maps).unwrap_or_default();
        // The map asked for, that being played, or the first.
        let now = now.strip_suffix(".json").unwrap_or(&now);
        let map = b
            .map
            .as_deref()
            .filter(|m| maps.contains(m))
            .or(maps.iter().copied().find(|m| *m == now));
        let map = map.or(maps.first().copied()).map(String::from);
        b.map.clone_from(&map);
        let Some((file, map)) = file.zip(map) else {
            b.plan = None;
            return;
        };
        if b.plan.as_ref().is_some_and(|p| p.0 == file && p.1 == map) {
            return;
        }
        // (Of another game nothing but its memory is at hand.)
        let world = self
            .game()
            .filter(|_| own.as_ref() == Some(&file))
            .and_then(|g| {
                let own = g.world(&format!("{map}.json"));
                own.or_else(|| self.own_map(&map))
            });
        let read = |s| match s {
            Source::Package(p, member) => p.load_map(&member).ok().map(|m| Plan::read(&m.0)),
            Source::File(f) | Source::Guest(_, Guest { map: f, .. }) => fio_json::parse_bytes(&fio_format::pack_maps::read(&f).ok()?)
                .ok()?
                .as_object()
                .map(Plan::read),
        };
        self.brains.plan = Some((file, map, world.and_then(read)));
    }

    pub(crate) fn save_minds(&mut self, path: &Path) {
        match std::fs::write(path, &self.brains.json) {
            Ok(()) => self.log("Info", format!("Bot brains saved to {}", path.display())),
            Err(e) => self.log("Error", format!("Could not save {}: {e}", path.display())),
        }
    }

    pub(crate) fn bot_brains_window(&mut self, ctx: &egui::Context) {
        if !self.brains.open {
            return;
        }
        ctx.request_repaint_after(REFRESH);
        let mut open = true;
        let mut save = false;
        let at = self.beside_3d(ctx, SIZE);
        let own = self.memory_file();
        let b = &mut self.brains;
        egui::Window::new("Bot Brains")
            .open(&mut open)
            .default_pos(at)
            .default_size(SIZE)
            .min_size(vec2(720.0, 420.0))
            .resizable(true)
            .show_dialog(ctx, |ui| save = b.show(ui, own.as_deref()));
        self.brains.open = open;
        if save {
            self.ask_minds();
        }
    }
}

impl BotBrains {
    #[cfg(test)]
    pub(crate) fn seen(&self) -> (bool, Option<Minds>, Option<Plan>) {
        (
            self.live,
            self.minds.clone(),
            self.plan.as_ref().and_then(|p| p.2.clone()),
        )
    }

    /// Whether it is to be saved.
    fn show(&mut self, ui: &mut Ui, own: Option<&Path>) -> bool {
        let mut save = false;
        ui.horizontal(|ui| {
            if self.games.len() > 1 {
                let shown = self.game.as_deref().or(own);
                let mut i = self
                    .games
                    .iter()
                    .position(|g| Some(g.0.as_path()) == shown)
                    .unwrap_or(0);
                let names: Vec<&str> = self.games.iter().map(|g| g.1.as_str()).collect();
                let (r, _) = ui.allocate_exact_size(vec2(200.0, 26.0), Sense::hover());
                if qt::combo(ui, r, sid("game"), &mut i, &names) {
                    self.game = Some(self.games[i].0.clone());
                    (self.who, self.map, self.at) = (None, None, None);
                }
            } else if let Some(g) = self.games.first() {
                ui.strong(&g.1);
            }
            ui.weak(match (self.live, self.minds.is_some()) {
                (true, true) => "Live, from the game being played",
                (false, true) => "As its last play left it",
                _ => "",
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_enabled_ui(self.minds.is_some(), |ui| {
                    let say = "All of it, as JSON, for a program of your own";
                    save = ui.button("Save JSON…").on_hover_text(say).clicked();
                    if ui.button("Copy JSON").on_hover_text(say).clicked() {
                        ui.ctx().copy_text(self.json.clone());
                    }
                });
            });
        });
        ui.add_space(4.0);
        let Some(minds) = &self.minds else {
            let text = match self.games.is_empty() {
                true => "No game has learned anything yet. Play one whose bots learn, such as Multiplayer.",
                false => "This game remembers nothing that its bots know.",
            };
            ui.add_space(20.0);
            ui.vertical_centered(|ui| ui.weak(text));
            return false;
        };
        let whole = ui.available_rect_before_wrap();
        // (Or the window would be as small as what is in it can be.)
        ui.expand_to_include_rect(whole);
        let (left, right) = whole.split_left_right_at_x(whole.min.x + 170.0);
        ui.scope_builder(
            egui::UiBuilder::new().max_rect(left.shrink2(vec2(0.0, 2.0))),
            |ui| {
                egui::ScrollArea::vertical()
                    .id_salt("who")
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        let all = [None]
                            .into_iter()
                            .chain(minds.minds.iter().map(|m| Some(&m.name)));
                        for who in all {
                            let name = who.map_or("Everyone", String::as_str);
                            if entry(ui, name, self.who.as_ref() == who) {
                                self.who = who.cloned();
                            }
                        }
                    });
            },
        );
        let mind = self
            .who
            .as_ref()
            .and_then(|w| minds.minds.iter().find(|m| m.name == *w));
        let right = Rect::from_min_max(right.min + vec2(12.0, 0.0), right.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
            let h = qt::tab_bar(
                ui,
                right.min,
                sid("tabs"),
                &["What they know", "JSON"],
                &mut self.tab,
            );
            ui.add_space(h + 6.0);
            if self.tab == 1 {
                json(ui, &self.json, self.who.as_deref());
                return;
            }
            let body = ui.available_rect_before_wrap();
            let (charts, map) = body.split_left_right_at_fraction(0.5);
            ui.scope_builder(egui::UiBuilder::new().max_rect(charts), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(("charts", &self.who))
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        ui.set_max_width(charts.width() - 16.0);
                        match mind {
                            Some(m) => one(ui, minds, m, self.map.as_deref()),
                            None => everyone(ui, minds, self.map.as_deref()),
                        }
                    });
            });
            let map = Rect::from_min_max(map.min + vec2(8.0, 0.0), map.max);
            ui.scope_builder(egui::UiBuilder::new().max_rect(map), |ui| {
                let maps = minds.maps();
                let Some(mut i) = self
                    .map
                    .as_ref()
                    .and_then(|m| maps.iter().position(|n| n == m))
                else {
                    return;
                };
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                if qt::combo(ui, r, sid("map"), &mut i, &maps) {
                    (self.map, self.at) = (Some(maps[i].into()), None);
                }
                let all = minds.together(maps[i]);
                let page = mind.map_or_else(|| all.clone(), |m| m.on(maps[i]));
                if let (Some(m), false) = (mind, page.facts.is_empty()) {
                    tiles(ui, minds, &page, &m.name);
                }
                let plan = self
                    .plan
                    .as_ref()
                    .filter(|p| p.1 == maps[i])
                    .and_then(|p| p.2.as_ref());
                match plan.filter(|p| p.bounds().is_some()) {
                    Some(plan) => from_above(ui, plan, &page, &all),
                    None => drop(ui.weak("Open this game to see its map here.")),
                }
            });
        });
        save
    }
}

fn sid(salt: &str) -> Id {
    Id::NULL.with(("bot brains", salt))
}

/// A key as a heading.
fn heading(key: &str) -> String {
    let mut c = key.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

fn thousands(n: i64) -> String {
    let digits = n.unsigned_abs().to_string();
    let mut out = String::from(if n < 0 { "-" } else { "" });
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// A row of the list at the left: clicked?
fn entry(ui: &mut Ui, name: &str, chosen: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    let fill = match (chosen, resp.hovered()) {
        (true, _) => PALETTE.select,
        (_, true) => PALETTE.field_hover,
        _ => Color32::TRANSPARENT,
    };
    ui.painter().rect_filled(r, 0.0, fill);
    qt::label(ui, r.shrink2(vec2(8.0, 0.0)), name, PALETTE.text);
    resp.clicked()
}

/// Of the one chosen its own part, of all everything.
fn json(ui: &mut Ui, all: &str, who: Option<&str>) {
    let one = who.and_then(|w| {
        let all = fio_json::parse(all).ok()?;
        Some(fio_json::dumps_indent(all.get("minds")?.get(w)?, 2))
    });
    let text = one.as_deref().unwrap_or(all);
    let high = ui.text_style_height(&egui::TextStyle::Monospace);
    let lines: Vec<&str> = text.lines().collect();
    egui::ScrollArea::both()
        .id_salt("json")
        .auto_shrink(false)
        .show_rows(ui, high, lines.len(), |ui, shown| {
            for line in &lines[shown] {
                ui.add(egui::Label::new(egui::RichText::new(*line).monospace()).extend());
            }
        });
}

fn section(ui: &mut Ui, minds: &Minds, key: &str, title: &str) {
    ui.add_space(8.0);
    ui.strong(title);
    if let Some(about) = minds.about.get(key) {
        ui.add(egui::Label::new(egui::RichText::new(about).color(PALETTE.note)).wrap());
    }
    ui.add_space(2.0);
}

/// The lists of a page as charts.
fn lists(ui: &mut Ui, minds: &Minds, page: &Page) {
    for (name, against) in page.pairs() {
        let Some(lost) = against else {
            section(ui, minds, &name, &heading(&name));
            bars(ui, page.list(&name));
            continue;
        };
        let place = name.strip_prefix("won").unwrap_or_default();
        section(ui, minds, "", &format!("Won and lost{place}"));
        against_each_other(ui, page.list(&name), page.list(&lost));
    }
}

fn one(ui: &mut Ui, minds: &Minds, m: &Mind, map: Option<&str>) {
    tiles(ui, minds, &m.page, &m.name);
    lists(ui, minds, &m.page);
    if let Some(map) = map {
        lists(ui, minds, &m.on(map));
    }
}

fn everyone(ui: &mut Ui, minds: &Minds, map: Option<&str>) {
    facts(ui, minds, map);
    // Lists of one another are a table: who, of whom.
    let mut names: Vec<&str> = minds
        .minds
        .iter()
        .flat_map(|m| &m.page.lists)
        .map(|l| l.0.as_str())
        .collect();
    names.sort_unstable();
    names.dedup();
    for name in names {
        section(ui, minds, name, &heading(name));
        table(ui, minds, name);
    }
    if let Some(map) = map {
        lists(ui, minds, &minds.together(map));
    }
}

/// Each one's facts, a row for each.
fn facts(ui: &mut Ui, minds: &Minds, map: Option<&str>) {
    let of_map = map.map(|m| minds.compared(Some(m))).unwrap_or_default();
    let all: Vec<_> = minds
        .compared(None)
        .into_iter()
        .map(|c| (c, None))
        .chain(of_map.into_iter().map(|c| (c, map)))
        .collect();
    if all.is_empty() {
        return;
    }
    egui::Grid::new(sid("facts"))
        .striped(true)
        .num_columns(all.len() + 1)
        .spacing(vec2(18.0, 3.0))
        .show(ui, |ui| {
            ui.label("");
            for ((fact, _), of) in &all {
                let about = minds.about.get(fact).map_or("", String::as_str);
                let says = of.map_or_else(|| about.to_string(), |m| format!("{about} ({m})"));
                ui.strong(heading(fact)).on_hover_text(says);
            }
            ui.end_row();
            let font = qt::font(ui);
            let wide: Vec<f32> = all
                .iter()
                .map(|c| qt::text_width(ui, &heading(&c.0 .0), &font))
                .collect();
            for m in &minds.minds {
                ui.label(egui::RichText::new(&m.name).color(PALETTE.dim));
                for (((_, rows), _), wide) in all.iter().zip(&wide) {
                    let n = rows
                        .iter()
                        .find(|r| r.0 == m.name)
                        .map_or_else(String::new, |r| thousands(r.1));
                    let (r, _) = ui.allocate_exact_size(vec2(*wide, 18.0), Sense::hover());
                    ui.painter().text(
                        r.right_center(),
                        Align2::RIGHT_CENTER,
                        n,
                        font.clone(),
                        PALETTE.text,
                    );
                }
                ui.end_row();
            }
        });
}

/// Facts, each a number with what it is.
fn tiles(ui: &mut Ui, minds: &Minds, page: &Page, who: &str) {
    ui.horizontal_wrapped(|ui| {
        for (fact, n) in &page.facts {
            let (r, resp) = ui.allocate_exact_size(vec2(118.0, 48.0), Sense::hover());
            ui.painter().rect_filled(r, 2.0, PALETTE.card);
            let at = r.min + vec2(10.0, 7.0);
            let font = qt::font(ui);
            ui.painter().text(
                at,
                Align2::LEFT_TOP,
                heading(fact),
                font.clone(),
                PALETTE.dim,
            );
            let large = egui::FontId::new(font.size * 1.5, qt::bold(ui).family);
            ui.painter().text(
                pos2(at.x, r.max.y - 5.0),
                Align2::LEFT_BOTTOM,
                thousands(*n),
                large,
                PALETTE.text,
            );
            if let Some(about) = minds.about.get(fact) {
                resp.on_hover_text(format!("{who}: {about}"));
            }
        }
    });
}

/// `text`, cut short where it is wider than `wide`.
fn short(ui: &Ui, text: &str, wide: f32) -> String {
    let font = qt::font(ui);
    if qt::text_width(ui, text, &font) <= wide {
        return text.into();
    }
    let mut out: Vec<char> = text.chars().collect();
    while out.pop().is_some() {
        let cut = format!("{}…", out.iter().collect::<String>().trim_end());
        if qt::text_width(ui, &cut, &font) <= wide {
            return cut;
        }
    }
    String::new()
}

const ROW: f32 = 20.0;
const BAR: f32 = 10.0;
const NAMES: f32 = 130.0;

/// A row of a chart with its name; where its bar can be.
fn row(ui: &mut Ui, name: &str, says: &str) -> Rect {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    if resp.hovered() {
        ui.painter().rect_filled(r, 0.0, PALETTE.card);
    }
    let names = Rect::from_min_size(r.min, vec2(NAMES, ROW));
    qt::label(ui, names, &short(ui, name, NAMES - 8.0), PALETTE.dim);
    resp.on_hover_text(says);
    Rect::from_min_max(
        pos2(names.max.x, r.center().y - BAR / 2.0),
        pos2(r.max.x, r.center().y + BAR / 2.0),
    )
}

/// The largest first.
fn sorted(rows: &[(String, i64)]) -> Vec<&(String, i64)> {
    let mut rows: Vec<_> = rows.iter().collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    rows
}

fn bars(ui: &mut Ui, rows: &[(String, i64)]) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let top = rows.iter().map(|r| r.1).max().unwrap_or(0).max(1) as f32;
    let numbers = 56.0;
    if rows.is_empty() {
        ui.weak("Nothing yet");
    }
    for (name, n) in sorted(rows) {
        let at = row(ui, name, &format!("{name}: {}", thousands(*n)));
        let wide = ((at.width() - numbers) * (*n).max(0) as f32 / top).max(2.0);
        let end = CornerRadius {
            ne: 4,
            se: 4,
            ..CornerRadius::ZERO
        };
        let bar = Rect::from_min_size(at.min, vec2(wide, BAR));
        ui.painter().rect_filled(bar, end, BLUE);
        let to = pos2(bar.max.x + 6.0, bar.center().y);
        ui.painter().text(
            to,
            Align2::LEFT_CENTER,
            thousands(*n),
            qt::font(ui),
            PALETTE.text,
        );
    }
    ui.spacing_mut().item_spacing.y = 6.0;
}

/// What was lost to the left, what was won to the right.
fn against_each_other(ui: &mut Ui, won: &[(String, i64)], lost: &[(String, i64)]) {
    let of = |list: &[(String, i64)], name: &str| {
        list.iter().find(|r| r.0 == name).map_or(0, |r| r.1.max(0))
    };
    let mut rows: Vec<(&str, i64, i64)> = won
        .iter()
        .map(|w| (w.0.as_str(), w.1.max(0), of(lost, &w.0)))
        .collect();
    let only = lost.iter().filter(|l| !won.iter().any(|w| w.0 == l.0));
    rows.extend(only.map(|l| (l.0.as_str(), 0, l.1.max(0))));
    // Where there is most to tell first.
    rows.sort_by(|a, b| (b.1 + b.2).cmp(&(a.1 + a.2)).then_with(|| a.0.cmp(b.0)));
    ui.horizontal(|ui| {
        ui.add_space(NAMES);
        key(ui, LOST, "Lost", true);
        key(ui, WON, "Won", true);
    });
    ui.spacing_mut().item_spacing.y = 0.0;
    let top = rows.iter().map(|r| r.1.max(r.2)).max().unwrap_or(0).max(1) as f32;
    let first = ui.cursor().min;
    let mut middle = None;
    for (name, won, lost) in rows {
        let at = row(
            ui,
            name,
            &format!("{name}: won {}, lost {}", thousands(won), thousands(lost)),
        );
        let c = at.center();
        middle = Some(c.x);
        let half = at.width() / 2.0 - 40.0;
        let wide = |n: i64| {
            if n > 0 {
                (half * n as f32 / top).max(2.0)
            } else {
                0.0
            }
        };
        let (w, l) = (wide(won), wide(lost));
        let round = |right: bool| match right {
            true => CornerRadius {
                ne: 4,
                se: 4,
                ..CornerRadius::ZERO
            },
            false => CornerRadius {
                nw: 4,
                sw: 4,
                ..CornerRadius::ZERO
            },
        };
        let p = ui.painter();
        p.rect_filled(
            Rect::from_min_max(pos2(c.x + 1.0, at.min.y), pos2(c.x + 1.0 + w, at.max.y)),
            round(true),
            WON,
        );
        p.rect_filled(
            Rect::from_min_max(pos2(c.x - 1.0 - l, at.min.y), pos2(c.x - 1.0, at.max.y)),
            round(false),
            LOST,
        );
        let font = qt::font(ui);
        if won > 0 {
            p.text(
                pos2(c.x + w + 7.0, c.y),
                Align2::LEFT_CENTER,
                thousands(won),
                font.clone(),
                PALETTE.text,
            );
        }
        if lost > 0 {
            p.text(
                pos2(c.x - l - 7.0, c.y),
                Align2::RIGHT_CENTER,
                thousands(lost),
                font,
                PALETTE.text,
            );
        }
    }
    if let Some(x) = middle {
        let y = first.y..=ui.min_rect().max.y;
        ui.painter()
            .vline(x, y, Stroke::new(1.0, PALETTE.border_hover));
    }
    ui.spacing_mut().item_spacing.y = 6.0;
}

/// A colour and what it stands for.
fn key(ui: &mut Ui, colour: Color32, says: &str, filled: bool) {
    let wide = qt::text_width(ui, says, &qt::font(ui)) + 18.0;
    let (r, _) = ui.allocate_exact_size(vec2(wide, 18.0), Sense::hover());
    let c = r.left_center() + vec2(5.0, 0.0);
    match filled {
        true => ui.painter().circle_filled(c, 5.0, colour),
        false => ui.painter().circle_stroke(c, 4.0, Stroke::new(1.5, colour)),
    };
    ui.painter().text(
        r.left_center() + vec2(15.0, 0.0),
        Align2::LEFT_CENTER,
        says,
        qt::font(ui),
        PALETTE.dim,
    );
}

/// Who (down) has how much of whom (across).
fn table(ui: &mut Ui, minds: &Minds, name: &str) {
    let mut of: Vec<&str> = minds
        .minds
        .iter()
        .flat_map(|m| m.page.list(name))
        .map(|l| l.0.as_str())
        .collect();
    of.sort_unstable();
    of.dedup();
    let most = minds
        .minds
        .iter()
        .flat_map(|m| m.page.list(name))
        .map(|l| l.1)
        .max()
        .unwrap_or(0)
        .max(1) as f32;
    let names = 84.0;
    let wide = ((ui.available_width() - names) / of.len().max(1) as f32).clamp(18.0, 56.0);
    let high = 20.0;
    egui::ScrollArea::horizontal()
        .id_salt(("table", name))
        .show(ui, |ui| {
            let size = vec2(
                names + wide * of.len() as f32,
                high * (minds.minds.len() + 1) as f32,
            );
            let (r, resp) = ui.allocate_exact_size(size, Sense::hover());
            let (font, p) = (qt::font(ui), ui.painter());
            for (x, whom) in of.iter().enumerate() {
                let at = pos2(
                    r.min.x + names + wide * (x as f32 + 0.5),
                    r.min.y + high / 2.0,
                );
                p.text(
                    at,
                    Align2::CENTER_CENTER,
                    short(ui, whom, wide - 4.0),
                    font.clone(),
                    PALETTE.dim,
                );
            }
            let over = resp.hover_pos();
            let mut says = None;
            for (y, m) in minds.minds.iter().enumerate() {
                let top = r.min.y + high * (y + 1) as f32;
                let at = Rect::from_min_size(pos2(r.min.x, top), vec2(names - 6.0, high));
                qt::label(ui, at, &short(ui, &m.name, names - 8.0), PALETTE.dim);
                for (x, whom) in of.iter().enumerate() {
                    let cell = Rect::from_min_size(
                        pos2(r.min.x + names + wide * x as f32, top),
                        vec2(wide, high),
                    );
                    let n = m
                        .page
                        .list(name)
                        .iter()
                        .find(|l| l.0 == *whom)
                        .map_or(0, |l| l.1);
                    let part = (n.max(0) as f32 / most).min(1.0);
                    let fill = PALETTE.card.lerp_to_gamma(BLUE, part);
                    p.rect_filled(cell.shrink(1.0), 1.0, fill);
                    if n > 0 && qt::text_width(ui, &thousands(n), &font) < wide - 4.0 {
                        p.text(
                            cell.center(),
                            Align2::CENTER_CENTER,
                            thousands(n),
                            font.clone(),
                            Color32::WHITE,
                        );
                    }
                    if over.is_some_and(|o| cell.contains(o)) {
                        says = Some(format!("{}: {name} {whom}, {}", m.name, thousands(n)));
                    }
                }
            }
            if let Some(says) = says {
                resp.on_hover_text(says);
            }
        });
}

/// A slice of a disc, from `from` to `to` of a turn, from the top. (One mesh:
/// of several polygons the seams would show.)
fn slice(c: Pos2, r: f32, from: f32, to: f32, colour: Color32) -> Shape {
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(c, colour);
    let parts = ((to - from) * 64.0).ceil().max(1.0) as u32;
    for i in 0..=parts {
        let turn = from + (to - from) * i as f32 / parts as f32 - 0.25;
        mesh.colored_vertex(
            c + r * egui::Vec2::angled(turn * std::f32::consts::TAU),
            colour,
        );
        if i > 0 {
            mesh.add_triangle(0, i, i + 1);
        }
    }
    Shape::mesh(mesh)
}

/// What is known at a place of the map.
#[derive(Default)]
struct There {
    won: i64,
    lost: i64,
    /// Of the lists that have no other, with how many.
    found: Vec<(String, i64)>,
    /// Others know of it.
    others: bool,
}

/// The map from above with what `page` knows on it; what others found
/// besides (`all`) is hollow.
fn from_above(ui: &mut Ui, plan: &Plan, page: &Page, all: &Page) {
    ui.horizontal_wrapped(|ui| {
        key(ui, WON, "Won", true);
        key(ui, LOST, "Lost", true);
        key(ui, BLUE, "Found", true);
        key(ui, PALETTE.dim, "Not found yet", false);
    });
    let mut there: std::collections::BTreeMap<&str, There> = Default::default();
    for (name, against) in page.pairs() {
        for (place, n) in page.list(&name) {
            let t = there.entry(place).or_default();
            match against {
                Some(_) => t.won += n.max(&0),
                None => t.found.push((name.clone(), *n)),
            }
        }
        for (place, n) in against.as_deref().map(|l| page.list(l)).unwrap_or_default() {
            there.entry(place).or_default().lost += n.max(&0);
        }
    }
    for (name, _) in all.pairs().iter().filter(|p| p.1.is_none()) {
        for (place, _) in all.list(name) {
            there.entry(place).or_default().others = true;
        }
    }
    let Some([x0, z0, x1, z1]) = plan.bounds() else {
        return;
    };
    let room = ui.available_size() - vec2(0.0, 4.0);
    let (whole, resp) = ui.allocate_exact_size(room.max(vec2(80.0, 80.0)), Sense::hover());
    let p = ui.painter().with_clip_rect(whole);
    p.rect_filled(whole, 2.0, PALETTE.backdrop);
    let inside = whole.shrink(16.0);
    let scale = (inside.width() / (x1 - x0).max(1.0)).min(inside.height() / (z1 - z0).max(1.0));
    let middle = vec2((x0 + x1) / 2.0, (z0 + z1) / 2.0);
    // (At the top, below its legend.)
    let centre = pos2(inside.center().x, inside.min.y + (z1 - z0) * scale / 2.0);
    let to = |x: f32, z: f32| centre + (vec2(x, z) - middle) * scale;
    for ([x0, z0, x1, z1], high) in &plan.blocks {
        let fill = PALETTE.window.lerp_to_gamma(PALETTE.off_border, *high);
        p.rect_filled(Rect::from_min_max(to(*x0, *z0), to(*x1, *z1)), 0.0, fill);
    }
    let most = there
        .values()
        .map(|t| t.won + t.lost)
        .max()
        .unwrap_or(0)
        .max(1) as f32;
    // On a small picture small ones, or they would cover each other.
    let largest = (inside.width().min(inside.height()) / 20.0).clamp(11.0, 20.0);
    let mut taken: Vec<Rect> = Vec::new();
    let mut nearest: Option<(f32, String)> = None;
    let mut marks: Vec<_> = there
        .iter()
        .filter_map(|(n, t)| Some((*n, t, plan.places.get(*n)?)))
        .collect();
    // The large ones first: a small one is not to be under them.
    marks.sort_by_key(|m| std::cmp::Reverse(m.1.won + m.1.lost));
    for (name, t, at) in &marks {
        let c = to(at[0], at[1]);
        let fights = t.won + t.lost;
        let mut r = 5.0;
        if fights > 0 {
            r = largest * (0.45 + 0.55 * (fights as f32 / most).sqrt());
            let share = t.won as f32 / fights as f32;
            p.circle_filled(c, r + 2.0, PALETTE.window);
            if t.won > 0 {
                p.add(slice(c, r, 0.0, share, WON));
            }
            if t.lost > 0 {
                p.add(slice(c, r, share, 1.0, LOST));
            }
            // (Its edge is smooth, a mesh's is not.)
            p.circle_stroke(c, r + 0.5, Stroke::new(2.0, PALETTE.window));
        }
        if !t.found.is_empty() {
            p.circle_filled(c, 6.5, PALETTE.window);
            p.circle_filled(c, 4.5, BLUE);
        } else if t.others {
            p.circle_filled(c, 6.5, PALETTE.window);
            p.circle_stroke(c, 4.5, Stroke::new(1.5, PALETTE.dim));
        }
        taken.push(Rect::from_center_size(c, egui::Vec2::splat(2.0 * r)));
        let Some(over) = resp.hover_pos() else {
            continue;
        };
        let far = over.distance(c);
        if far < r.max(12.0) && nearest.as_ref().is_none_or(|n| far < n.0) {
            let mut says = vec![name.to_string()];
            if fights > 0 {
                says.push(format!(
                    "Won {}, lost {}",
                    thousands(t.won),
                    thousands(t.lost)
                ));
            }
            says.extend(
                t.found
                    .iter()
                    .map(|(of, n)| format!("{}: {}", heading(of), thousands(*n))),
            );
            if t.others && t.found.is_empty() {
                says.push("Not found yet, though others have".into());
            }
            nearest = Some((far, says.join("\n")));
        }
    }
    // Names where there is room for them; the others are said when pointed at.
    let font = qt::font(ui);
    for (i, (name, _, at)) in marks.iter().enumerate() {
        let c = to(at[0], at[1]);
        let r = taken[i].height() / 2.0;
        let size = vec2(qt::text_width(ui, name, &font) + 6.0, font.size + 5.0);
        let spots = [
            c + vec2(0.0, r + size.y / 2.0 + 2.0),
            c - vec2(0.0, r + size.y / 2.0 + 2.0),
        ];
        let free = spots
            .map(|s| Rect::from_center_size(s, size))
            .into_iter()
            .find(|b| {
                let clear = taken
                    .iter()
                    .enumerate()
                    .all(|(k, t)| k == i || !t.intersects(*b));
                clear && whole.contains_rect(*b)
            });
        if let Some(b) = free {
            p.rect_filled(b, 2.0, PALETTE.backdrop.gamma_multiply(0.75));
            p.text(
                b.center(),
                Align2::CENTER_CENTER,
                name,
                font.clone(),
                PALETTE.text,
            );
            taken.push(b);
        }
    }
    p.rect_stroke(
        whole,
        2.0,
        Stroke::new(1.0, PALETTE.popup_border),
        StrokeKind::Inside,
    );
    if let Some((_, says)) = nearest {
        resp.on_hover_text_at_pointer(says);
    }
}

#[cfg(test)]
#[path = "minds_ui_tests.rs"]
mod tests;

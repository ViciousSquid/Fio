//! Monster Debug (F7 in Play, `monsterdebug`, `editor/monster_debug.py`)
//! and Bot Debug (`botdebug`, `editor/bot_debug.py`): two windows beside the
//! 3D view that watch the AI (`fio_app::ai_debug`), and the sight lines
//! Monster Debug draws in it. A closed window samples nothing.

use crate::qt::{self, ShowDialog};
use crate::App;
use egui::{vec2, Color32, Id, Sense};
use fio_app::ai_debug::{self, History, Sample, OVERVIEW, TABLES};
use fio_app::debug_draw::Line;
use fio_world::Handle;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct AiDebug {
    pub(crate) monsters: bool,
    pub(crate) bots: bool,
    /// Monster Debug's "Sight lines".
    sight_lines: bool,
    tab: usize,
    /// The chosen monster, and the chosen bot: their rows are marked.
    chosen: Option<Handle>,
    bot: Option<Handle>,
    /// Bring the chosen row into view once.
    reveal: bool,
    sample: Sample,
    history: History,
    /// When the last sample was taken; when the first.
    at: Option<Instant>,
    began: Option<Instant>,
}

impl AiDebug {
    fn open(&self) -> bool {
        self.monsters || self.bots
    }

    /// Whether the AI is to note sight lines and what it decides.
    pub(crate) fn watching(&self) -> bool {
        self.monsters && self.sight_lines
    }
}

/// `REFRESH_MS`.
const REFRESH: Duration = Duration::from_millis(250);

impl App {
    /// `show_monster_debug(owner, focus)`: open, in Play with sight lines.
    pub(crate) fn show_monster_debug(&mut self, focus: Option<Handle>) {
        let playing = self.playing();
        let d = &mut self.ai_debug;
        d.monsters = true;
        d.sight_lines = playing;
        d.at = None;
        if focus.is_some() {
            (d.chosen, d.reveal) = (focus, true);
        }
        self.request_redraw();
    }

    pub(crate) fn hide_monster_debug(&mut self) {
        self.ai_debug.monsters = false;
        self.ai_debug.sight_lines = false;
        self.request_redraw();
    }

    /// F7 in Play (`toggle_monster_debug`).
    pub(crate) fn toggle_monster_debug(&mut self) {
        if self.ai_debug.monsters {
            self.hide_monster_debug();
        } else {
            self.show_monster_debug(None);
        }
        let on = if self.ai_debug.monsters { "ON" } else { "OFF" };
        self.play_toast(format!("Monster Debug: {on}"));
    }

    /// `monsterdebug [on|off]`.
    pub(crate) fn cmd_monster_debug(&mut self, a: &str) {
        match a.trim().to_lowercase().as_str() {
            "" | "on" | "1" => self.show_monster_debug(None),
            "off" | "0" => self.hide_monster_debug(),
            _ => self.log("Error", "Usage: monsterdebug [on|off]"),
        }
    }

    /// `botdebug [on|off]`.
    pub(crate) fn cmd_bot_debug(&mut self, a: &str) {
        match a.trim().to_lowercase().as_str() {
            "" | "on" => (self.ai_debug.bots, self.ai_debug.at) = (true, None),
            "off" => self.ai_debug.bots = false,
            _ => self.log("Error", "Usage: botdebug [on|off]"),
        }
        self.request_redraw();
    }

    /// Where the World is home: sample the monsters for the open windows
    /// ([`REFRESH`]), take what the AI noted, and give its sight lines.
    pub(crate) fn sync_ai_debug(&mut self, over: &mut Vec<Line>) {
        let watching = self.ai_debug.watching();
        let paused = self.world_paused();
        if let Some(s) = self.session.as_mut() {
            s.monsters.ai.set_watched(watching);
            if let Some(w) = &mut s.monsters.ai.watch {
                for l in &w.lines {
                    let [a, b] = [l.from, l.to].map(|v| [v.x, v.y, v.z]);
                    let c = ai_debug::sight_colour(l.sight);
                    over.push([a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1], c[2], c[3]]);
                }
                for line in std::mem::take(&mut w.log) {
                    self.ui.console.log("MonsterAI", line);
                }
            }
        }
        let d = &mut self.ai_debug;
        if !d.open() || d.at.is_some_and(|t| t.elapsed() < REFRESH) {
            return;
        }
        let now = Instant::now();
        d.at = Some(now);
        d.sample = ai_debug::sample(&self.ed.world, self.session.as_ref(), paused);
        let began = *d.began.get_or_insert(now);
        d.history.note(&d.sample, (now - began).as_secs_f64());
    }

    pub(crate) fn ai_debug_windows(&mut self, ctx: &egui::Context) {
        if !self.ai_debug.open() {
            return;
        }
        // Fresh facts a few times a second, though nothing else moves.
        ctx.request_repaint_after(REFRESH);
        self.monster_debug_window(ctx);
        self.bot_debug_window(ctx);
    }

    fn monster_debug_window(&mut self, ctx: &egui::Context) {
        if !self.ai_debug.monsters {
            return;
        }
        let mut open = true;
        let at = self.beside_3d(ctx, vec2(860.0, 520.0));
        let playing = self.playing();
        let mut hitboxes = self.tools.hitboxes;
        let d = &mut self.ai_debug;
        egui::Window::new("Monster Debug")
            .open(&mut open)
            .default_pos(at)
            .default_size(vec2(860.0, 520.0))
            .min_size(vec2(560.0, 320.0))
            .resizable(true)
            .show_dialog(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_enabled_ui(playing, |ui| {
                            switch(ui, "Hitboxes", &mut hitboxes)
                                .on_hover_text("Outline the spheres player shots must touch, in pink");
                            switch(ui, "Sight lines", &mut d.sight_lines).on_hover_text(
                                "Each monster's line of sight to its target in the 3D view: green when\n\
                                 clear, red when blocked, orange through a portal or to a noise it\n\
                                 investigates. The AI's decisions are also written to the Debug Console.",
                            );
                        });
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(egui::Label::new(d.sample.monster_status()).wrap());
                        });
                    });
                });
                let bar = ui.cursor().min;
                let titles = TABLES.map(|t| t.0);
                let h = qt::tab_bar(ui, bar, sid("monster_debug_tabs"), &titles, &mut d.tab);
                ui.add_space(h + 4.0);
                let rows: Vec<_> = d
                    .sample
                    .rows
                    .iter()
                    .map(|r| (r.thing, &r.cells[d.tab][..]))
                    .collect();
                let reveal = std::mem::take(&mut d.reveal);
                let picked = table(ui, titles[d.tab], TABLES[d.tab].1, &rows, d.chosen, reveal);
                d.chosen = picked.or(d.chosen);
            });
        self.tools.hitboxes = hitboxes;
        if !open {
            self.hide_monster_debug();
        }
    }

    fn bot_debug_window(&mut self, ctx: &egui::Context) {
        if !self.ai_debug.bots {
            return;
        }
        let mut open = true;
        let at = self.beside_3d(ctx, vec2(620.0, 560.0));
        let d = &mut self.ai_debug;
        egui::Window::new("Bot Debug")
            .open(&mut open)
            .default_pos(at)
            .default_size(vec2(620.0, 560.0))
            .min_size(vec2(520.0, 340.0))
            .resizable(true)
            .show_dialog(ctx, |ui| {
                ui.add(egui::Label::new(d.sample.bot_status()).wrap());
                ui.add_space(4.0);
                let whole = ui.available_height();
                let rows: Vec<_> = d
                    .sample
                    .rows
                    .iter()
                    .map(|r| (r.thing, &r.overview[..]))
                    .collect();
                ui.allocate_ui(vec2(ui.available_width(), (whole * 0.4).min(24.0 * (rows.len() + 2) as f32)), |ui| {
                    let picked = table(ui, "bots", &OVERVIEW, &rows, d.bot, false);
                    d.bot = picked.or(d.bot);
                });
                ui.add_space(6.0);
                // The chosen bot, or the first.
                let rows = &d.sample.rows;
                let bot = rows.iter().find(|r| Some(r.thing) == d.bot).or(rows.first());
                let Some(bot) = bot else {
                    ui.weak("This map has no monsters.");
                    return;
                };
                ui.strong(&bot.name);
                egui::ScrollArea::vertical()
                    .id_salt("bot-facts")
                    .max_height((ui.available_height() - 120.0).max(60.0))
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        egui::Grid::new("bot-facts")
                            .striped(true)
                            .num_columns(2)
                            .min_col_width(220.0)
                            .show(ui, |ui| {
                                for (name, value) in &bot.details {
                                    ui.label(*name);
                                    ui.label(value);
                                    ui.end_row();
                                }
                            });
                    });
                ui.add_space(6.0);
                ui.strong("Recent decision changes");
                egui::ScrollArea::vertical()
                    .id_salt("bot-history")
                    .auto_shrink(false)
                    .stick_to_bottom(true)
                    .show(ui, |ui| {
                        for line in d.history.of(bot.thing) {
                            ui.monospace(line);
                        }
                    });
            });
        if !open {
            self.ai_debug.bots = false;
        }
    }

    /// Play ended: nothing is watched any more (`_toggle_play_mode`).
    pub(crate) fn end_ai_watch(&mut self) {
        self.ai_debug.sight_lines = false;
        self.ai_debug.at = None;
    }
}

fn switch(ui: &mut egui::Ui, text: &str, on: &mut bool) -> egui::Response {
    let w = qt::text_width(ui, text, &qt::font(ui)) + 30.0;
    let (r, _) = ui.allocate_exact_size(vec2(w, 22.0), Sense::hover());
    qt::check(ui, r, sid(("ai_debug", text)), on, text)
}

/// A table of text, its header kept in place, whole rows chosen: the row
/// clicked. `reveal` scrolls to the chosen one.
fn table(
    ui: &mut egui::Ui,
    salt: &str,
    columns: &[&str],
    rows: &[(Handle, &[String])],
    chosen: Option<Handle>,
    reveal: bool,
) -> Option<Handle> {
    const PAD: f32 = 7.0;
    let font = qt::font(ui);
    let bold = qt::bold(ui);
    let row_h = (ui.fonts_mut(|f| f.row_height(&font)) + 6.0).round();
    // As wide as the widest of each column (what is measured, egui caches).
    let mut wide: Vec<f32> = columns
        .iter()
        .map(|c| qt::text_width(ui, c, &bold))
        .collect();
    for (_, cells) in rows {
        for (w, c) in wide.iter_mut().zip(*cells) {
            *w = w.max(qt::text_width(ui, c, &font).min(360.0));
        }
    }
    let wide: Vec<f32> = wide.into_iter().map(|w| (w + 2.0 * PAD).ceil()).collect();
    let total = wide.iter().sum::<f32>().max(ui.available_width());
    let mut hit = None;
    egui::ScrollArea::horizontal()
        .id_salt((salt, "across"))
        .auto_shrink(false)
        .show(ui, |ui| {
            let line = |ui: &egui::Ui, r: egui::Rect, cells: &mut dyn Iterator<Item = &str>, strong: bool| {
                let mut x = r.min.x;
                for (text, w) in cells.zip(&wide) {
                    let cell = egui::Rect::from_min_size(egui::pos2(x, r.min.y), vec2(*w, r.height()));
                    let f = if strong { bold.clone() } else { font.clone() };
                    let ink = if strong { Color32::WHITE } else { ui.visuals().text_color() };
                    let clip = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
                    let at = cell.left_center() + vec2(PAD, 0.0);
                    clip.text(at, egui::Align2::LEFT_CENTER, text, f, ink);
                    x += w;
                }
            };
            let (r, _) = ui.allocate_exact_size(vec2(total, row_h), Sense::hover());
            ui.painter().rect_filled(r, 0.0, Color32::from_gray(0x33));
            line(ui, r, &mut columns.iter().copied(), true);
            egui::ScrollArea::vertical()
                .id_salt((salt, "down"))
                .auto_shrink(false)
                .show_rows(ui, row_h - ui.spacing().item_spacing.y, rows.len(), |ui, shown| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for i in shown {
                        let (thing, cells) = rows[i];
                        let (r, resp) = ui.allocate_exact_size(vec2(total, row_h), Sense::click());
                        let fill = if chosen == Some(thing) {
                            ui.visuals().selection.bg_fill
                        } else if i % 2 == 1 {
                            ui.visuals().faint_bg_color
                        } else {
                            Color32::TRANSPARENT
                        };
                        ui.painter().rect_filled(r, 0.0, fill);
                        line(ui, r, &mut cells.iter().map(String::as_str), false);
                        if resp.clicked() {
                            hit = Some(thing);
                        }
                    }
                    if reveal {
                        if let Some(i) = rows.iter().position(|r| Some(r.0) == chosen) {
                            let top = ui.min_rect().min.y + i as f32 * row_h;
                            let r = egui::Rect::from_min_size(
                                egui::pos2(ui.min_rect().min.x, top),
                                vec2(1.0, row_h),
                            );
                            ui.scroll_to_rect(r, Some(egui::Align::Center));
                        }
                    }
                });
        });
    hit
}

fn sid(salt: impl std::hash::Hash + std::fmt::Debug) -> Id {
    Id::NULL.with(egui::IdSalt::new(salt))
}

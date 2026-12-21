//! The Debug Console's UI (`editor/debug_console.py`'s `DebugConsole`, and
//! the Play overlay of `engine/qt_game_view.py`): the Properties dock's
//! "Properties | Debug Console" tabs, the console's toolbar, log and command
//! line, and Play's command line over the bottom of the 3D view.
//!
//! The log is laid out once per change (its revision, the filter, the width
//! and the font), not every frame.

use crate::qt;
use crate::App;
use egui::text::{LayoutJob, TextFormat};
use egui::{pos2, vec2, Align2, Color32, FontFamily, FontId, Rect, Stroke};
use fio_app::console::{category_color, Entry, CATEGORY_COLORS, ECHO_COLOR};
use std::sync::Arc;

/// The console's text size (`FONT_SIZE_DEFAULT`, points).
const FONT_PT: f32 = 10.0;
/// Play's command line: its height and placeholder.
const OVERLAY_H: f32 = 36.0;
/// How many of the latest messages show above Play's command line.
const OVERLAY_LINES: usize = 8;
const OVERLAY_HINT: &str = "Enter Command (or type help)   Esc to close";
const INPUT_HINT: &str = "Enter Command (or type help)";
const LOG_FILL: Color32 = Color32::from_rgb(0x1a, 0x1a, 0x1a);
const LOG_BORDER: Color32 = Color32::from_rgb(0x33, 0x33, 0x33);

/// The log as last laid out, and what it was laid out for.
#[derive(Default)]
pub(crate) struct LogCache {
    key: Option<(u64, Option<String>, u32, u32)>,
    galley: Option<Arc<egui::Galley>>,
}

/// Play's command line (one for the run, so focus can be asked for it).
fn play_console_id() -> egui::Id {
    egui::Id::NULL.with(egui::IdSalt::new("play-console"))
}

fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}

fn mono(px: f32) -> FontId {
    FontId::new(px, FontFamily::Monospace)
}

/// The shown entries as one text: each line in its category's colour; a
/// typed command orange, a blank line above it (`_ECHO_HTML`).
fn log_job<'a>(entries: impl Iterator<Item = &'a Entry>, px: f32, wrap: f32) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap;
    let mut first = true;
    for e in entries {
        let (text, colour) = match e {
            Entry::Log { category, text } => (text.as_str(), rgb(category_color(category))),
            Entry::Echo(c) => {
                let f = TextFormat { font_id: mono(px), color: rgb(ECHO_COLOR), ..Default::default() };
                // `<br>] cmd<br>`: a blank line above it.
                job.append(if first { "] " } else { "\n\n] " }, 0.0, f.clone());
                job.append(c, 0.0, f);
                first = false;
                continue;
            }
            Entry::Toast { level, text, count, .. } => {
                // A card in the level's colours (`TOAST_STYLES`): its icon in
                // the accent, its words, and `×N` once repeated.
                let st = level.style();
                let card = |color| TextFormat { font_id: mono(px), color: rgb(color), background: rgb(st.body), ..Default::default() };
                if !first {
                    job.append("\n", 0.0, TextFormat { font_id: mono(px), ..Default::default() });
                }
                job.append(&format!(" {} ", st.icon), 0.0, card(st.accent));
                job.append(&format!("{text} "), 0.0, card(st.text));
                if *count > 1 {
                    job.append(&format!("\u{d7}{count} "), 0.0, card(st.accent));
                }
                first = false;
                continue;
            }
        };
        let f = TextFormat { font_id: mono(px), color: colour, ..Default::default() };
        if !first {
            job.append("\n", 0.0, f.clone());
        }
        job.append(text, 0.0, f);
        first = false;
    }
    job
}

impl App {
    /// The Properties dock: its two tabs and the one shown. The console
    /// works in Play too; the properties do not.
    pub(crate) fn properties_dock(&mut self, ui: &mut egui::Ui, body: Rect, playing: bool) {
        let inner = body.shrink(6.0);
        let mut tab = self.ui.console_tab as usize;
        let w = ui
            .scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                qt::vertical_tab_bar(ui, inner.min, ui.scope_id().with("props-tabs"), &["Properties", "Console"], &mut tab)
            })
            .inner;
        if (tab == 1) != self.ui.console_tab {
            self.ui.console_tab = tab == 1;
            self.ui.console.scroll_to_end = true;
        }
        let page = Rect::from_min_max(pos2(inner.min.x + w + 6.0, inner.min.y), inner.max);
        if self.ui.console_tab {
            self.console_panel(ui, page);
        } else {
            ui.scope_builder(egui::UiBuilder::new().max_rect(page.shrink2(vec2(4.0, 0.0))), |ui| {
                ui.add_enabled_ui(!playing, |ui| {
                    egui::ScrollArea::vertical().id_salt("props").auto_shrink(false).show(ui, |ui| self.property_page(ui));
                });
            });
        }
    }

    /// The console: "Filter:" and its categories, Clear; the log; the
    /// command line.
    fn console_panel(&mut self, ui: &mut egui::Ui, r: Rect) {
        let q = qt::p();
        let font = qt::font(ui);
        let row_h = (font.size * 1.35 + 10.0).round();
        // The toolbar.
        let bar = Rect::from_min_size(r.min, vec2(r.width(), row_h));
        let label_w = qt::text_width(ui, "Filter:", &qt::bold(ui)) + 4.0;
        ui.painter().text(pos2(bar.min.x, bar.center().y), Align2::LEFT_CENTER, "Filter:", qt::bold(ui), Color32::from_gray(0x88));
        let mut labels: Vec<&str> = CATEGORY_COLORS.iter().map(|(c, _)| *c).collect();
        labels.sort_unstable();
        labels.insert(0, "All");
        let mut current = match &self.ui.console.filter {
            Some(f) => labels.iter().position(|l| l == f).unwrap_or(0),
            None => 0,
        };
        let combo_w = 200.0f32.min((bar.width() - label_w - 90.0).max(80.0));
        let combo = Rect::from_min_size(pos2(bar.min.x + label_w + 8.0, bar.min.y), vec2(combo_w, row_h));
        if qt::combo(ui, combo, ui.scope_id().with("console-filter"), &mut current, &labels) {
            self.ui.console.filter = (current > 0).then(|| labels[current].to_string());
            self.ui.console.scroll_to_end = true;
        }
        let clear = Rect::from_min_size(pos2(combo.max.x + 8.0, bar.min.y), vec2(64.0, row_h));
        let n = self.ui.console.entries().len();
        if qt::button(ui, clear, ui.scope_id().with("console-clear"), "Clear", false)
            .on_hover_text(format!("{n} message{}", if n == 1 { "" } else { "s" }))
            .clicked()
        {
            self.ui.console.clear();
        }
        // The command line, at the foot.
        let input = Rect::from_min_max(pos2(r.min.x, r.max.y - row_h), r.max);
        // The log between.
        let log = Rect::from_min_max(pos2(r.min.x, bar.max.y + 4.0), pos2(r.max.x, input.min.y - 4.0));
        if log.height() > 8.0 {
            ui.painter().rect_filled(log, 0.0, LOG_FILL);
            ui.painter().rect_stroke(log, 0.0, Stroke::new(1.0, LOG_BORDER), egui::StrokeKind::Inside);
            let px = FONT_PT * 96.0 / 72.0;
            let wrap = (log.width() - 18.0).max(40.0);
            let key = (self.ui.console.revision, self.ui.console.filter.clone(), wrap as u32, px as u32);
            if self.console_log.key.as_ref() != Some(&key) {
                let job = log_job(self.ui.console.shown(), px, wrap);
                self.console_log.galley = Some(ui.fonts_mut(|f| f.layout_job(job)));
                self.console_log.key = Some(key);
            }
            let galley = self.console_log.galley.clone();
            let stick = std::mem::take(&mut self.ui.console.scroll_to_end);
            ui.scope_builder(egui::UiBuilder::new().max_rect(log.shrink(4.0)), |ui| {
                // Kept at the end while it is there; a new message brings
                // it back (`_refresh_console` scrolls to the end).
                let mut area = egui::ScrollArea::vertical().id_salt("console-log").auto_shrink(false).stick_to_bottom(true);
                if stick {
                    area = area.vertical_scroll_offset(1.0e7); // egui clamps it (f32::MAX overflows to NaN)
                }
                let out = area.show(ui, |ui| {
                    if let Some(g) = galley {
                        ui.add(egui::Label::new(g).selectable(true));
                    }
                });
                // The offset is clamped by the last frame's size: until the
                // end is reached, ask again.
                let end = (out.content_size.y - out.inner_rect.height()).max(0.0);
                if stick && out.state.clamped_offset().y + 1.0 < end {
                    self.ui.console.scroll_to_end = true;
                    ui.ctx().request_repaint();
                }
            });
        }
        let id = ui.scope_id().with("console-input");
        if self.console_line(ui, input, id, INPUT_HINT, Some(q.field)) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        if std::mem::take(&mut self.console_focus) {
            ui.memory_mut(|m| m.request_focus(id));
        }
    }

    /// A command line: Up/Down walk the history, Enter runs the line. True
    /// when a line ran (the field keeps the keyboard).
    fn console_line(&mut self, ui: &mut egui::Ui, r: Rect, id: egui::Id, hint: &str, fill: Option<Color32>) -> bool {
        let focused = ui.memory(|m| m.has_focus(id));
        if focused {
            let (up, down) = ui.input_mut(|i| {
                (i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp), i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown))
            });
            let c = &mut self.ui.console;
            let step = if up { c.history_up().map(str::to_string) } else if down { c.history_down().map(str::to_string) } else { None };
            if let Some(line) = step {
                c.input = line;
                // The cursor to the line's end.
                if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), id) {
                    let end = egui::text::CCursor::new(c.input.chars().count());
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                    st.store(ui.ctx(), id);
                }
            } else if down {
                c.input.clear();
            }
        }
        let px = FONT_PT * 96.0 / 72.0 + 1.0;
        let edit = egui::TextEdit::singleline(&mut self.ui.console.input)
            .id(id)
            .font(mono(px))
            .hint_text(hint)
            .text_color(rgb(ECHO_COLOR))
            .margin(vec2(10.0, 6.0))
            .desired_width(r.width());
        // The overlay's line has no frame of its own (`border: none`).
        let edit = match fill {
            Some(c) => edit.background_color(c),
            None => edit.frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(10, 6))),
        };
        let resp = ui.put(r, edit);
        if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            let line = std::mem::take(&mut self.ui.console.input);
            self.console_submit(&line);
            self.ui.console.reset_history_position();
            return true;
        }
        false
    }

    /// Play's console: a command line over the bottom of the 3D view
    /// (`_open_console_overlay`); Enter runs the line and closes it, Esc
    /// closes it.
    pub(crate) fn console_overlay(&mut self, ui: &mut egui::Ui, view: Rect) {
        if !self.ui.console_overlay {
            return;
        }
        let r = Rect::from_min_max(pos2(view.min.x, view.max.y - OVERLAY_H), view.max);
        let id = play_console_id();
        // `rgba(10, 10, 10, 220)`, a 2 px orange line along the top.
        let fill = Color32::from_rgba_unmultiplied(10, 10, 10, 220);
        ui.painter().rect_filled(r, 0.0, fill);
        // Play fills the window, so the replies show above the line while
        // it is open: the latest few, newest at the foot.
        let px = FONT_PT * 96.0 / 72.0;
        let lines: Vec<&Entry> = self.ui.console.entries().iter().rev().take(OVERLAY_LINES).collect();
        if !lines.is_empty() {
            let job = log_job(lines.into_iter().rev(), px, r.width() - 20.0);
            let g = ui.fonts_mut(|f| f.layout_job(job));
            // At most a dozen lines tall (`help` is longer): its foot shows.
            let shown = g.size().y.min(12.0 * px * 1.3);
            let back = Rect::from_min_max(pos2(r.min.x, r.min.y - shown - 12.0), pos2(r.max.x, r.min.y));
            ui.painter().rect_filled(back, 0.0, Color32::from_rgba_unmultiplied(10, 10, 10, 160));
            let top = r.min.y - 6.0 - g.size().y;
            ui.painter().with_clip_rect(back.shrink2(vec2(0.0, 6.0))).galley(pos2(r.min.x + 10.0, top), g, Color32::WHITE);
        }
        let ran = self.console_line(ui, r.shrink2(vec2(0.0, 2.0)).translate(vec2(0.0, 1.0)), id, OVERLAY_HINT, None);
        ui.painter().line_segment([r.left_top(), r.right_top()], Stroke::new(2.0, rgb(ECHO_COLOR)));
        if std::mem::take(&mut self.console_focus) || !ran && !ui.memory(|m| m.has_focus(id)) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        if ran {
            self.close_console_overlay();
        }
    }

    /// The key below Escape: in Play the overlay opens or closes; editing,
    /// the Properties dock shows the console, or the properties again.
    pub(crate) fn toggle_console(&mut self) {
        if self.playing() {
            if self.ui.console_overlay {
                self.close_console_overlay();
            } else {
                self.open_console_overlay();
            }
            return;
        }
        use fio_app::docks::DockId;
        let shown = self.ui.docks.get(DockId::Properties).is_some_and(|d| d.visible);
        self.ui.docks.set_visible(DockId::Properties, true);
        if shown && self.ui.console_tab {
            self.ui.console_tab = false;
        } else {
            self.ui.console_tab = true;
            self.ui.console.scroll_to_end = true;
            self.console_focus = true;
        }
    }

    pub(crate) fn open_console_overlay(&mut self) {
        self.ui.console_overlay = true;
        self.ui.console.input.clear();
        self.ui.console.reset_history_position();
        self.console_focus = true;
        self.keys.clear();
        self.grab(false);
        self.want_grab = false;
    }

    pub(crate) fn close_console_overlay(&mut self) {
        self.ui.console_overlay = false;
        self.egui_ctx.memory_mut(|m| m.surrender_focus(play_console_id()));
        if self.playing() && self.pause.is_none() {
            // Closing the console after a successful pick ends the inspection
            // and resumes Play. Closing it before a click leaves the picker
            // armed and the cursor free for the viewport.
            if self.console_pick.as_ref().is_some_and(|p| p.selected.is_some()) {
                self.clear_console_pick();
            }
            if self.console_pick.is_some() {
                self.want_grab = false;
                self.grab(false);
            } else {
                self.want_grab = true;
            }
        }
    }
}

/// The key below Escape, whatever the layout prints on it (`console_key.py`):
/// the grave position (Backquote; on a Mac's ISO keyboard, the Section key,
/// which reports IntlBackslash), or a key that types ` ~ § ±.
pub(crate) fn is_console_key(event: &winit::event::KeyEvent) -> bool {
    use winit::keyboard::{KeyCode, PhysicalKey};
    match event.physical_key {
        PhysicalKey::Code(KeyCode::Backquote) => return true,
        PhysicalKey::Code(KeyCode::IntlBackslash) if cfg!(target_os = "macos") => return true,
        _ => {}
    }
    matches!(event.text.as_deref(), Some("`" | "~" | "§" | "±"))
}

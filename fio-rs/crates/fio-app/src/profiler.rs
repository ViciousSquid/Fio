//! Debug > Profiler: every thread's work on one timeline (`fio_prof`).
//!
//! Rows are threads (the UI, the World's owner, the renderer, the worker
//! pool); bars are the named spans each ran, nested ones below their
//! parent. Gaps are time a thread spent waiting, which is what a timeline
//! is for (ARCHITECTURE, "Soma on cores"). Recording runs only while the
//! window is open.

use std::collections::VecDeque;

use egui::{pos2, vec2, Color32, Rect, Sense, Stroke, Ui};
use fio_prof::Span;

/// How far back spans are kept, nanoseconds.
const KEEP_NS: u64 = 3_000_000_000;
/// Nesting levels drawn per thread.
const LANES: usize = 4;
const LANE_H: f32 = 9.0;
const LABEL_W: f32 = 120.0;
/// Stages listed under the timeline, longest in all first.
const SUMMARY_ROWS: usize = 16;

struct Row {
    thread: String,
    order: u32,
    spans: VecDeque<Span>,
}

pub struct Profiler {
    open: bool,
    paused: bool,
    /// The visible stretch of time, milliseconds.
    window_ms: f32,
    rows: Vec<Row>,
    /// The right edge of the timeline (the last collection, or the moment
    /// it was paused), nanoseconds.
    newest: u64,
}

impl Default for Profiler {
    fn default() -> Self {
        Self { open: false, paused: false, window_ms: 50.0, rows: Vec::new(), newest: 0 }
    }
}

impl Profiler {
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Open or close the window; recording follows it.
    pub fn set_open(&mut self, open: bool) {
        self.open = open;
        fio_prof::set_enabled(open);
        if !open {
            self.rows.clear();
            fio_prof::take();
        }
    }

    /// Take what the threads recorded since the last frame.
    pub fn collect(&mut self) {
        if !self.open {
            return;
        }
        let taken = fio_prof::take();
        if self.paused {
            return; // dropped: the frozen picture stays as it was
        }
        self.newest = fio_prof::now_ns();
        for t in taken {
            let row = match self.rows.iter().position(|r| r.order == t.order) {
                Some(i) => &mut self.rows[i],
                None => {
                    self.rows.push(Row { thread: t.thread, order: t.order, spans: VecDeque::new() });
                    self.rows.sort_by_key(|r| r.order);
                    let i = self.rows.iter().position(|r| r.order == t.order).unwrap();
                    &mut self.rows[i]
                }
            };
            row.spans.extend(t.spans);
        }
        let floor = self.newest.saturating_sub(KEEP_NS);
        for r in &mut self.rows {
            while r.spans.front().is_some_and(|s| s.end_ns < floor) {
                r.spans.pop_front();
            }
        }
    }

    /// The window's contents.
    pub fn ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let label = if self.paused { "Resume" } else { "Pause" };
            if ui.button(label).clicked() {
                self.paused = !self.paused;
            }
            ui.label("Showing");
            ui.add(egui::Slider::new(&mut self.window_ms, 1.0..=1000.0).logarithmic(true).suffix(" ms"));
        });
        if self.rows.is_empty() {
            ui.label("Recording. Spans appear as the editor, Play and the workers run.");
            return;
        }
        let span_ns = (self.window_ms as f64 * 1e6) as u64;
        let from = self.newest.saturating_sub(span_ns);
        let row_h = LANES as f32 * LANE_H + 6.0;
        let width = ui.available_width().max(200.0);
        let (rect, resp) = ui.allocate_exact_size(vec2(width, 18.0 + row_h * self.rows.len() as f32), Sense::hover());
        let painter = ui.painter_at(rect);
        let p = crate::qt::p();
        painter.rect_filled(rect, 2.0, p.backdrop);
        let x0 = rect.min.x + LABEL_W;
        let w = (rect.max.x - x0).max(1.0);
        let x_of = |ns: u64| x0 + ((ns.saturating_sub(from)) as f64 / span_ns.max(1) as f64 * w as f64) as f32;
        // Time ticks along the top.
        let step_ms = nice_step(self.window_ms as f64 / 8.0);
        let mut t = 0.0;
        while t <= self.window_ms as f64 {
            let x = x0 + (t / self.window_ms as f64) as f32 * w;
            painter.line_segment([pos2(x, rect.min.y + 14.0), pos2(x, rect.max.y)], Stroke::new(1.0, p.field));
            painter.text(pos2(x + 2.0, rect.min.y + 1.0), egui::Align2::LEFT_TOP, format!("-{:.1}", self.window_ms as f64 - t), egui::FontId::monospace(10.0), p.note);
            t += step_ms;
        }
        let hover = resp.hover_pos();
        let mut tip: Option<(Span, String)> = None;
        for (i, row) in self.rows.iter().enumerate() {
            let top = rect.min.y + 18.0 + row_h * i as f32;
            painter.text(pos2(rect.min.x + 4.0, top + 2.0), egui::Align2::LEFT_TOP, &row.thread, egui::FontId::proportional(12.0), p.dim);
            for s in row.spans.iter().filter(|s| s.end_ns >= from && (s.depth as usize) < LANES) {
                let y = top + 2.0 + s.depth as f32 * LANE_H;
                let r = Rect::from_min_max(pos2(x_of(s.start_ns).max(x0), y), pos2(x_of(s.end_ns).max(x0 + 1.0), y + LANE_H - 1.0));
                let r = if r.width() < 1.0 { Rect::from_min_size(r.min, vec2(1.0, r.height())) } else { r };
                painter.rect_filled(r, 1.0, colour_of(s.name));
                if hover.is_some_and(|h| r.contains(h)) {
                    tip = Some((*s, row.thread.clone()));
                }
            }
        }
        if let Some((s, thread)) = tip {
            resp.on_hover_text(format!("{}\n{:.3} ms on {thread}", s.name, (s.end_ns - s.start_ns) as f64 / 1e6));
        }
        ui.separator();
        self.summary(ui, from);
    }

    /// Per stage over the visible stretch: how often, how long in all, the
    /// longest.
    fn summary(&self, ui: &mut Ui, from: u64) {
        let mut stats: Vec<(&'static str, usize, u64, u64)> = Vec::new();
        for row in &self.rows {
            for s in row.spans.iter().filter(|s| s.start_ns >= from) {
                let d = s.end_ns - s.start_ns;
                match stats.iter_mut().find(|e| e.0 == s.name) {
                    Some(e) => {
                        e.1 += 1;
                        e.2 += d;
                        e.3 = e.3.max(d);
                    }
                    None => stats.push((s.name, 1, d, d)),
                }
            }
        }
        stats.sort_by(|a, b| b.2.cmp(&a.2));
        stats.truncate(SUMMARY_ROWS);
        {
            egui::Grid::new("profiler-summary").striped(true).num_columns(4).show(ui, |ui| {
                for h in ["stage", "count", "total ms", "longest ms"] {
                    ui.strong(h);
                }
                ui.end_row();
                for (name, n, total, most) in stats {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                        ui.painter().rect_filled(r, 1.0, colour_of(name));
                        ui.monospace(name);
                    });
                    ui.monospace(n.to_string());
                    ui.monospace(format!("{:.3}", total as f64 / 1e6));
                    ui.monospace(format!("{:.3}", most as f64 / 1e6));
                    ui.end_row();
                }
            });
        }
    }
}

/// A tick spacing of 1, 2 or 5 times a power of ten, near `ms`.
fn nice_step(ms: f64) -> f64 {
    let base = 10f64.powf(ms.max(1e-6).log10().floor());
    [1.0, 2.0, 5.0, 10.0].iter().map(|m| m * base).find(|&s| s >= ms).unwrap_or(10.0 * base)
}

/// A steady colour per stage name, muted to sit in the dark look.
fn colour_of(name: &str) -> Color32 {
    let mut h: u32 = 2166136261;
    for b in name.bytes() {
        h = (h ^ b as u32).wrapping_mul(16777619);
    }
    let hue = (h % 360) as f32 / 360.0;
    egui::ecolor::Hsva::new(hue, 0.55, 0.75, 1.0).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticks_and_colours_are_steady() {
        assert_eq!(nice_step(6.25), 10.0);
        assert_eq!(nice_step(1.5), 2.0);
        assert_eq!(nice_step(0.3), 0.5);
        assert_eq!(colour_of("tick"), colour_of("tick"));
        assert_ne!(colour_of("tick"), colour_of("physics"));
    }
}

//! Play's three message lines: what a map's LogicCamera or the console
//! (`message`, `message2`, `message3`) shows over the game.
//!
//! Python reference: `engine/view_messages.py` (`show_view_message*`,
//! `_draw_queued_view_message`). Each line shows one message for seven
//! seconds, fading in and out over a second (message 3, in the HUD's
//! Rushford face, over 1.25), the next queued behind it; a message is cut
//! to 50 characters. The three share one anchor a tenth of the view right
//! of centre, stacked up from the bottom: message 3, then 2, then 1.

use std::collections::VecDeque;

use egui::{pos2, Color32, Painter, Rect};

use crate::hud_text::{self, Face, Font};

/// Seconds a message shows.
pub(crate) const SHOWN: f64 = 7.0;
/// `text[:50]`.
pub(crate) const LONGEST: usize = 50;

#[derive(Default)]
struct Line {
    text: String,
    started: f64,
    queue: VecDeque<String>,
}

/// The three lines (index 0 is message 1).
#[derive(Default)]
pub(crate) struct Messages {
    lines: [Line; 3],
}

/// `str(text).strip()[:50]`.
fn clip(text: &str) -> String {
    text.trim().chars().take(LONGEST).collect()
}

/// The opacity of a message `elapsed` seconds in, fading over `fade`.
pub(crate) fn opacity(elapsed: f64, fade: f64) -> f64 {
    let fade = fade.clamp(0.0, 3.5);
    let out = SHOWN - fade;
    let o = if elapsed < fade {
        if fade > 0.0 { elapsed / fade } else { 1.0 }
    } else if elapsed < out {
        1.0
    } else if fade > 0.0 {
        (SHOWN - elapsed) / fade
    } else {
        0.0
    };
    o.clamp(0.0, 1.0)
}

impl Messages {
    /// `show_view_message` / `2` / `3` (`line` 1-3) at time `now`.
    pub(crate) fn show(&mut self, line: usize, text: &str, now: f64) {
        let text = clip(text);
        if text.is_empty() {
            return;
        }
        let l = &mut self.lines[line.clamp(1, 3) - 1];
        if !l.text.is_empty() && (now - l.started < SHOWN || !l.queue.is_empty()) {
            l.queue.push_back(text);
            return;
        }
        l.text = text;
        l.started = now;
    }

    /// What `line` (1-3) shows, and how many wait for it.
    #[cfg(test)]
    pub(crate) fn shown(&self, line: usize) -> (&str, usize) {
        let l = &self.lines[line - 1];
        (&l.text, l.queue.len())
    }

    /// Whether any line shows or waits (the view keeps drawing).
    pub(crate) fn busy(&self) -> bool {
        self.lines.iter().any(|l| !l.text.is_empty())
    }

    /// `_draw_view_message`, `2`, `3`, over the view `rect`.
    pub(crate) fn draw(&mut self, painter: &Painter, rect: Rect, now: f64) {
        let msg = Font::pt(Face::UiBold, 14.0);
        let rushford = Font::pt(Face::Hud(1), 56.0);
        let row = msg.metrics().height().max(rushford.metrics().height()) + 6.0;
        let (w, h) = (rect.width().floor(), rect.height().floor());
        for (k, (font, slot, fade)) in [(msg, 2.0, 1.0), (msg, 1.0, 1.0), (rushford, 0.0, 1.25)].into_iter().enumerate() {
            let l = &mut self.lines[k];
            if l.text.is_empty() {
                continue;
            }
            let mut elapsed = now - l.started;
            if elapsed >= SHOWN {
                match l.queue.pop_front() {
                    Some(next) => {
                        l.text = next;
                        l.started = now;
                        elapsed = 0.0;
                    }
                    None => {
                        l.text.clear();
                        continue;
                    }
                }
            }
            let alpha = opacity(elapsed, fade) as f32;
            let width = hud_text::advance(painter, font, &l.text);
            let baseline = h - 20.0 - font.metrics().descent - row * slot;
            let cx = (w / 2.0).floor() + (w * 0.10).floor();
            let x = cx - (width / 2.0).floor();
            let mut p = painter.clone();
            p.multiply_opacity(alpha);
            hud_text::shadowed(
                &p,
                pos2(rect.left() + x, rect.top() + baseline),
                2.0,
                &l.text,
                font,
                Color32::BLACK,
                Color32::from_gray(200),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_fade_and_queue() {
        assert_eq!(opacity(0.5, 1.0), 0.5);
        assert_eq!(opacity(3.0, 1.0), 1.0);
        assert_eq!(opacity(6.5, 1.0), 0.5);
        assert!((opacity(0.625, 1.25) - 0.5).abs() < 1e-12);
        let mut m = Messages::default();
        m.show(1, "  first  ", 0.0);
        m.show(1, "second", 1.0);
        m.show(1, "", 2.0);
        assert_eq!(m.lines[0].text, "first");
        assert_eq!(m.lines[0].queue.len(), 1);
        // Past seven seconds with nothing queued, a new one starts at once.
        m.show(3, &"x".repeat(80), 0.0);
        assert_eq!(m.lines[2].text.len(), LONGEST);
        m.lines[2].text = "old".into();
        m.show(3, "new", 8.0);
        assert_eq!(m.lines[2].text, "new");
    }
}

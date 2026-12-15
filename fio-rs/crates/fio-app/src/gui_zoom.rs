//! Play's GUI screens on the app's side: the use key (E) and the Zoom
//! screen's leave key (Tab) handed to the session, the camera a Zoom screen
//! takes, and the HUD's use prompt.
//!
//! Python reference: `editor/main_window.py` (Key_E in play:
//! `set_use_key_pressed`), `engine/view_hud.py::ViewHud._key_prompt`,
//! `_key_prompt_layout`, `_draw_key_prompt`, `_draw_drawn_keycap` (the
//! prompt: a keycap and its action, centred at 0.80 of the view's height,
//! fading in over 0.15 s and out over 0.3 s). The Zoom interaction is the
//! port's own (`fio_sim::gui_runtime`). Escape is not touched: it keeps its
//! Play meaning (the pause menu) while a screen is zoomed.

use std::time::Instant;

use egui::{pos2, vec2, Color32, FontId, Painter, Rect, Stroke};
use fio_sim::gui_runtime::ViewShape;
use fio_sim::session::PlaySession;
use winit::keyboard::KeyCode;

/// `ViewHud.KEY_PROMPT_FADE_IN`, `KEY_PROMPT_FADE_OUT`, `KEY_PROMPT_HEIGHT`.
const FADE_IN: f32 = 0.15;
const FADE_OUT: f32 = 0.3;
const HEIGHT: f32 = 0.80;
/// The key the prompt names.
const USE_KEY: &str = "E";

/// What Play's GUI screens need from the app between hand-offs.
#[derive(Default)]
pub(crate) struct PlayGui {
    /// E pressed: the next ticks get the use key.
    use_key: bool,
    /// Tab pressed: the engaged Zoom screen is left.
    leave: bool,
    /// As of the last hand-off: the use prompt, and whether a Zoom screen
    /// holds the player.
    prompt: Option<&'static str>,
    pub(crate) holds: bool,
    /// The prompt as drawn: its action, its opacity, when it was drawn.
    shown: Option<&'static str>,
    alpha: f32,
    drawn_at: Option<Instant>,
}

impl PlayGui {
    /// A key pressed in Play with the mouse taken: E and Tab are the
    /// screens'. Returns whether it was one.
    pub(crate) fn key(&mut self, k: KeyCode) -> bool {
        match k {
            KeyCode::KeyE => self.use_key = true,
            KeyCode::Tab => self.leave = true,
            _ => return false,
        }
        true
    }

    /// Hand the keys to the session with the next ticks, and the view the
    /// Zoom pose is fitted to (`size` in pixels, `fov_y` degrees).
    pub(crate) fn feed(&mut self, s: &mut PlaySession, size: Option<[u32; 2]>, fov_y: f32) {
        if std::mem::take(&mut self.use_key) {
            s.queue_use_key();
        }
        if std::mem::take(&mut self.leave) {
            s.leave_gui();
        }
        if let Some([w, h]) = size {
            s.set_gui_view(ViewShape {
                aspect: w.max(1) as f64 / h.max(1) as f64,
                fov_y: (fov_y as f64).to_radians(),
                height_px: h.max(1) as f64,
            });
        }
    }

    /// Read what the frame draws from the session.
    pub(crate) fn read(&mut self, s: &PlaySession) {
        self.prompt = s.gui_prompt();
        self.holds = s.gui_holds_player();
    }

    /// Play stopped.
    pub(crate) fn clear(&mut self) {
        *self = PlayGui::default();
    }

    /// `_key_prompt` + `_draw_key_prompt`: the use prompt over the view
    /// `rect`, fading in and out.
    pub(crate) fn draw_prompt(&mut self, painter: &Painter, rect: Rect) {
        let now = Instant::now();
        let dt = self.drawn_at.map_or(0.0, |t| (now - t).as_secs_f32().clamp(0.0, 0.25));
        self.drawn_at = Some(now);
        if let Some(p) = self.prompt {
            self.shown = Some(p);
            self.alpha = (self.alpha + dt / FADE_IN).min(1.0);
        } else {
            self.alpha = (self.alpha - dt / FADE_OUT).max(0.0);
            if self.alpha <= 0.0 {
                self.shown = None;
            }
        }
        let Some(action) = self.shown else {
            return;
        };
        if self.alpha <= 0.0 {
            return;
        }
        let a = self.alpha;
        let font = FontId::proportional(14.0);
        let line = painter.ctx().fonts_mut(|f| f.row_height(&font));
        let cap_h = (line * 1.8).round();
        let cap_w = cap_h;
        let space = (cap_h * 0.35).round();
        let text_w = painter
            .ctx()
            .fonts_mut(|f| f.layout_no_wrap(action.to_string(), font.clone(), Color32::WHITE).size().x);
        let total = cap_w + space + text_w;
        let x = rect.left() + ((rect.width() - total) / 2.0).floor();
        let top = rect.top() + (rect.height() * HEIGHT).floor() - (cap_h / 2.0).floor();
        let fade = |c: Color32| c.gamma_multiply(a);
        // `_draw_drawn_keycap`: shadow, skirt, dished face, legend.
        let cap = Rect::from_min_size(pos2(x, top), vec2(cap_w, cap_h));
        painter.rect_filled(cap.translate(vec2(1.5, 3.0)), 0.0, fade(Color32::from_black_alpha(110)));
        painter.rect_filled(cap, 0.0, fade(Color32::from_rgb(35, 35, 36)));
        painter.rect_stroke(cap, 0.0, Stroke::new(1.0, fade(Color32::from_black_alpha(200))), egui::StrokeKind::Inside);
        let inset = cap_h * 0.1;
        let face = Rect::from_min_max(
            pos2(cap.left() + inset, cap.top() + inset * 0.7),
            pos2(cap.right() - inset, cap.bottom() - inset * 1.5),
        );
        painter.rect_filled(face, cap_h * 0.12, fade(Color32::from_rgb(52, 52, 55)));
        painter.text(face.center(), egui::Align2::CENTER_CENTER, USE_KEY, FontId::proportional(cap_h * 0.45), fade(Color32::WHITE));
        // The action, grey with a black shadow.
        let text_at = pos2(x + cap_w + space, top + cap_h / 2.0);
        painter.text(text_at + vec2(2.0, 2.0), egui::Align2::LEFT_CENTER, action, font.clone(), fade(Color32::BLACK));
        painter.text(text_at, egui::Align2::LEFT_CENTER, action, font, fade(Color32::from_gray(200)));
    }
}

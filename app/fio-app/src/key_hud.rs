//! Play's on-screen key indicators: keyboard keys as pictures and RMB as a mouse icon.
//!
//! Python reference: `engine/view_hud.py` -- `PLAY_MODE_KEYS`,
//! `prompt_place` (`[Display] prompt`), `KEY_PROMPT`, `ViewHud._key_prompt`
//! (the use prompt fading in over 0.15 s and out over 0.3 s),
//! `show_key_tip` / `_key_tip` (the `tip` command: six seconds, 0.6 s
//! fades), `_key_prompt_layout` / `_draw_key_prompt` (keycap, action and a
//! door's key item centred at 0.80 of the view's height), `_draw_item_key`,
//! `_draw_key_hint` (Play's opening hint: `[ESC] Pause`, `[F1] Fullscreen`
//! at the top or bottom for three seconds, `qt_game_view`'s
//! `_play_mode_hint_timer`), `_keycap_width`, `_key_image`, `_draw_keycap`,
//! and `_draw_hud`'s plain message (centred 50 px
//! below the middle, the door's key item under it).
//!
//! Every key is one picture, the blank `assets/editor/keys/key.png` (loose or
//! in `editor.fiopak`; its body is `KEY_IMAGE_BODY` of it), with the key's
//! name written on top. A wide key (Space, Backspace, `Ctrl+K`) is the same
//! picture with its middle lengthened. Use shows the mouse.
//! Pictures are decoded once and kept; a frame with nothing to show draws
//! nothing and allocates nothing.

use std::collections::HashMap;
use std::fmt::Write;
use std::time::Instant;

use egui::{pos2, vec2, Align2, Color32, FontFamily, FontId, Painter, Rect, Stroke, TextureHandle};

use crate::hud_text::{self, Face, Font};

/// `PLAY_MODE_KEYS`.
pub(crate) const PLAY_MODE_KEYS: [(&str, &str); 2] = [("ESC", "Pause"), ("F1", "Fullscreen")];
/// `_play_mode_hint_timer.start(3000)`.
const PLAY_HINT_SECONDS: f32 = 3.0;
/// `KEY_PROMPT_FADE_IN`, `KEY_PROMPT_FADE_OUT`, `KEY_PROMPT_HEIGHT`.
const FADE_IN: f32 = 0.15;
const FADE_OUT: f32 = 0.3;
const HEIGHT: f32 = 0.80;
/// `KEY_TIP_SECONDS`, `KEY_TIP_FADE`.
const TIP_SECONDS: f32 = 6.0;
const TIP_FADE: f32 = 0.6;
/// `KEY_IMAGE`, `KEY_IMAGE_BODY`.
const KEY_IMAGE_BODY: f32 = 200.0 / 256.0;
const BLANK_KEY: &str = "assets/editor/keys/key.png";
/// How much of the picture each end is, and where on the body the name is.
const KEY_IMAGE_END: f32 = 96.0 / 256.0;
const KEY_LETTER: f32 = 89.0 / 200.0;
/// The space bar's length, in heights.
const SPACE_BAR: f32 = 3.6;
/// `_cached_prompt_key_size`.
const ITEM_KEY_SIZE: f32 = 64.0;
/// `_hud_msg_font`: Fio UI bold at 14 points.
fn msg_font() -> Font {
    Font::pt(Face::UiBold, 14.0)
}
/// `hud_margin`: the opening hint's distance from the edge.
const HINT_MARGIN: f32 = 20.0;
const GREY: Color32 = Color32::from_rgb(200, 200, 200);

/// `[Display] prompt`: where Play's opening hint goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) enum PromptPlace {
    #[default]
    Top,
    Bottom,
    Off,
}

impl PromptPlace {
    /// `prompt_place(config)`: anything unknown is the default (top).
    pub(crate) fn parse(value: Option<&str>) -> PromptPlace {
        match value.map(|v| v.trim().to_ascii_lowercase()).as_deref() {
            Some("bottom") => PromptPlace::Bottom,
            Some("off") => PromptPlace::Off,
            _ => PromptPlace::Top,
        }
    }
}

/// `KEY_PROMPT.match(text)`: `[RMB] Open` as `("RMB", "Open")`.
pub(crate) fn split_key_prompt(text: &str) -> Option<(&str, &str)> {
    let t = text.trim_start();
    let rest = t.strip_prefix('[')?;
    let close = rest.find(']')?;
    let key = &rest[..close];
    if key.is_empty() || key.chars().count() > 8 {
        return None;
    }
    Some((key.trim(), rest[close + 1..].trim()))
}

/// One key prompt as drawn: key, action, a door's key item.
#[derive(Clone, Debug, PartialEq)]
struct Prompt {
    key: String,
    action: String,
    item: Option<String>,
}

/// The key indicators' state between frames.
#[derive(Default)]
pub(crate) struct KeyHud {
    images: HashMap<String, Option<TextureHandle>>,
    assets: Option<fio_sim::assets::Assets>,
    /// As of the last hand-off: the HUD message and its key item.
    message: String,
    item: Option<String>,
    /// The use prompt as drawn and its opacity (`_key_prompt_held`,
    /// `_key_prompt_alpha`), when it was last drawn.
    held: Option<Prompt>,
    alpha: f32,
    drawn_at: Option<Instant>,
    /// `_key_tip`: key, words, shown at.
    tip: Option<(String, String, Instant)>,
    /// `_play_mode_hint`: shown since.
    hint_since: Option<Instant>,
    pub(crate) place: PromptPlace,
    /// What the use key is called on this view, where it is not the right
    /// mouse button (a key the user bound to `use`, the second player's).
    use_label: Option<String>,
}

impl KeyHud {
    /// Play started: the opening hint shows.
    pub(crate) fn start(&mut self, place: PromptPlace) {
        self.clear();
        self.place = place;
        self.hint_since = Some(Instant::now());
    }

    /// They were another renderer's.
    pub(crate) fn forget_pictures(&mut self) {
        self.images.clear();
    }

    /// What the prompts call the use key: `None` is the right mouse button.
    pub(crate) fn name_use(&mut self, key: Option<&str>) {
        if self.use_label.as_deref() != key {
            self.use_label = key.map(str::to_string);
        }
    }

    /// [`split_key_prompt`] of the message, whose use key may be a longer one
    /// ("Backspace").
    fn prompt(&self) -> Option<(&str, &str)> {
        let own = self.use_label.as_deref().and_then(|key| {
            let rest = self.message.strip_prefix('[')?.strip_prefix(key)?;
            Some((key, rest.strip_prefix(']')?.trim()))
        });
        own.or_else(|| split_key_prompt(&self.message))
    }

    /// Play stopped.
    pub(crate) fn clear(&mut self) {
        self.message.clear();
        self.item = None;
        self.held = None;
        self.alpha = 0.0;
        self.drawn_at = None;
        self.tip = None;
        self.hint_since = None;
    }

    /// The tick's HUD message (`current_hud_message`) and the key item it
    /// names (`current_hud_key_name`); a GUI screen's use prompt is the
    /// message `[RMB] <action>`.
    pub(crate) fn read(&mut self, message: &str, item: Option<&str>, gui_prompt: Option<&str>) {
        match gui_prompt {
            Some(action) => {
                self.message.clear();
                let _ = write!(
                    self.message,
                    "[{}] {action}",
                    self.use_label.as_deref().unwrap_or("RMB")
                );
                self.item = None;
            }
            None => {
                let ours;
                let message = match (&self.use_label, message.strip_prefix("[RMB]")) {
                    (Some(label), Some(rest)) => {
                        ours = format!("[{label}]{rest}");
                        &ours
                    }
                    _ => message,
                };
                if self.message != message {
                    self.message.clear();
                    self.message.push_str(message);
                }
                if self.item.as_deref() != item {
                    self.item = item.map(str::to_string);
                }
            }
        }
    }

    /// Lend or take back the pictures: two views, one set of them.
    pub(crate) fn swap_images(&mut self, other: &mut KeyHud) {
        std::mem::swap(&mut self.images, &mut other.images);
        std::mem::swap(&mut self.assets, &mut other.assets);
    }

    /// `show_key_tip(text)`: whether it named a key.
    pub(crate) fn show_tip(&mut self, text: &str) -> bool {
        let Some((key, words)) = split_key_prompt(text) else {
            return false;
        };
        self.tip = Some((key.to_string(), words.to_string(), Instant::now()));
        true
    }

    /// The blank key, decoded once.
    fn blank_key(&mut self, ctx: &egui::Context, root: &std::path::Path) -> Option<TextureHandle> {
        if let Some(t) = self.images.get(BLANK_KEY) {
            return t.clone();
        }
        let t = self.load(ctx, root, BLANK_KEY);
        self.images.insert(BLANK_KEY.to_string(), t.clone());
        t
    }

    fn load(
        &mut self,
        ctx: &egui::Context,
        root: &std::path::Path,
        path: &str,
    ) -> Option<TextureHandle> {
        let assets = self
            .assets
            .get_or_insert_with(|| fio_sim::assets::Assets::new(root));
        assets
            .bytes(path)
            .and_then(|b| crate::settings_ui::png_rgba(&b))
            .map(|img| ctx.load_texture(path, img, egui::TextureOptions::LINEAR))
    }

    /// A key item's picture (`Prop.get_key_pixmap`), decoded once.
    fn item_image(
        &mut self,
        ctx: &egui::Context,
        root: &std::path::Path,
        key_name: &str,
    ) -> Option<TextureHandle> {
        let name = format!("item:{key_name}");
        if let Some(t) = self.images.get(&name) {
            return t.clone();
        }
        let path = fio_entities::prop::key_sprite_path(key_name);
        let t = self.load(ctx, root, path);
        self.images.insert(name, t.clone());
        t
    }

    /// `_draw_keycap`: the mouse, or the blank key with `label` on it.
    fn draw_keycap(
        &mut self,
        painter: &Painter,
        root: &std::path::Path,
        cap: Rect,
        label: &str,
        alpha: f32,
    ) {
        if label == "RMB" {
            draw_mouse_button_icon(painter, cap, alpha);
            return;
        }
        if let Some(tex) = self.blank_key(painter.ctx(), root) {
            // Its two ends as they are, and the middle as long as it must be.
            let side = cap.height() / KEY_IMAGE_BODY;
            let size = vec2(cap.width() + side - cap.height(), side);
            let r = Rect::from_center_size(cap.center(), size);
            let end = side * KEY_IMAGE_END;
            let xs = [r.left(), r.left() + end, r.right() - end, r.right()];
            let us = [0.0, KEY_IMAGE_END, 1.0 - KEY_IMAGE_END, 1.0];
            for i in 0..3 {
                painter.image(
                    tex.id(),
                    Rect::from_min_max(pos2(xs[i], r.top()), pos2(xs[i + 1], r.bottom())),
                    Rect::from_min_max(pos2(us[i], 0.0), pos2(us[i + 1], 1.0)),
                    Color32::WHITE.gamma_multiply(alpha),
                );
            }
        }
        painter.text(
            pos2(cap.center().x, cap.top() + cap.height() * KEY_LETTER),
            Align2::CENTER_CENTER,
            label,
            keycap_font(cap.height()),
            Color32::from_gray(242).gamma_multiply(alpha),
        );
    }

    /// Draw the indicators over the Play view `rect` (`_draw_hud`'s key
    /// part). `root` is the project folder the pictures are read from.
    pub(crate) fn draw(&mut self, painter: &Painter, rect: Rect, root: &std::path::Path) {
        let now = Instant::now();
        let dt = self
            .drawn_at
            .map_or(0.0, |t| (now - t).as_secs_f32().clamp(0.0, 0.25));
        self.drawn_at = Some(now);
        // `_key_prompt(msg, prompt_key)`.
        let shown = self.prompt().map(|(k, a)| (k.to_string(), a.to_string()));
        match shown {
            Some((key, action)) => {
                let item = self.item.clone();
                let same = self
                    .held
                    .as_ref()
                    .is_some_and(|p| p.key == key && p.action == action && p.item == item);
                if !same {
                    self.held = Some(Prompt {
                        key: key.to_string(),
                        action: action.to_string(),
                        item,
                    });
                }
                self.alpha = (self.alpha + dt / FADE_IN).min(1.0);
            }
            None => {
                self.alpha = (self.alpha - dt / FADE_OUT).max(0.0);
                if self.alpha <= 0.0 {
                    self.held = None;
                }
            }
        }
        let mut prompt = self
            .held
            .clone()
            .filter(|_| self.alpha > 0.0)
            .map(|p| (p, self.alpha));
        if prompt.is_none() {
            prompt = self.tip_now(now);
        } else if let Some((_, _, at)) = &self.tip {
            if now.duration_since(*at).as_secs_f32() >= TIP_SECONDS {
                self.tip = None;
            }
        }
        if let Some((p, alpha)) = prompt {
            self.draw_key_prompt(painter, rect, root, &p, alpha);
        }
        let has_message = !self.message.is_empty();
        if has_message && self.prompt().is_none() {
            self.draw_message(painter, rect, root);
        }
        if let Some(since) = self.hint_since {
            if now.duration_since(since).as_secs_f32() >= PLAY_HINT_SECONDS {
                self.hint_since = None;
            } else if !has_message && self.place != PromptPlace::Off {
                self.draw_key_hint(
                    painter,
                    rect,
                    root,
                    &PLAY_MODE_KEYS,
                    self.place == PromptPlace::Top,
                );
            }
        }
    }

    /// `_key_tip()`: the tip showing now and its opacity.
    fn tip_now(&mut self, now: Instant) -> Option<(Prompt, f32)> {
        let (key, words, at) = self.tip.as_ref()?;
        let elapsed = now.duration_since(*at).as_secs_f32();
        if elapsed >= TIP_SECONDS {
            self.tip = None;
            return None;
        }
        let alpha = 1.0f32
            .min(elapsed / TIP_FADE)
            .min((TIP_SECONDS - elapsed) / TIP_FADE);
        (alpha > 0.0).then(|| {
            (
                Prompt {
                    key: key.clone(),
                    action: words.clone(),
                    item: None,
                },
                alpha,
            )
        })
    }

    /// `_key_prompt_layout` + `_draw_key_prompt`.
    fn draw_key_prompt(
        &mut self,
        painter: &Painter,
        rect: Rect,
        root: &std::path::Path,
        p: &Prompt,
        alpha: f32,
    ) {
        let font = msg_font();
        let m = font.metrics();
        let cap_h = (m.height() * 1.8).round();
        let cap_w = keycap_width(painter, &p.key, cap_h);
        let space = (cap_h * 0.35).round();
        let text_w = if p.action.is_empty() {
            0.0
        } else {
            hud_text::advance(painter, font, &p.action)
        };
        let item = if p.item.is_some() { ITEM_KEY_SIZE } else { 0.0 };
        let total = cap_w
            + if p.action.is_empty() {
                0.0
            } else {
                space + text_w
            }
            + if p.item.is_some() { space + item } else { 0.0 };
        let x = rect.left() + ((rect.width() - total) / 2.0).floor();
        let top = rect.top() + (rect.height() * HEIGHT).floor() - (cap_h / 2.0).floor();
        let cap = Rect::from_min_size(pos2(x, top), vec2(cap_w, cap_h));
        self.draw_keycap(painter, root, cap, &p.key, alpha);
        let text_x = x + cap_w + space;
        if !p.action.is_empty() {
            let baseline = top + ((cap_h + m.ascent - m.descent) / 2.0).floor();
            shadowed(painter, pos2(text_x, baseline), &p.action, font, alpha);
        }
        if let Some(key_name) = &p.item {
            let item_x = text_x
                + if p.action.is_empty() {
                    0.0
                } else {
                    text_w + space
                };
            let item_y = top + ((cap_h - item) / 2.0).floor();
            self.draw_item_key(painter, root, key_name, pos2(item_x, item_y), alpha);
        }
    }

    /// `_draw_item_key`: a key item's picture, `ITEM_KEY_SIZE` square
    /// (its aspect kept), or a drawn key.
    fn draw_item_key(
        &mut self,
        painter: &Painter,
        root: &std::path::Path,
        key_name: &str,
        at: egui::Pos2,
        alpha: f32,
    ) {
        match self.item_image(painter.ctx(), root, key_name) {
            Some(tex) => {
                let [w, h] = tex.resolution();
                let k = (ITEM_KEY_SIZE / w.max(1) as f32).min(ITEM_KEY_SIZE / h.max(1) as f32);
                let size = vec2(w as f32 * k, h as f32 * k);
                let min = pos2(at.x + ((ITEM_KEY_SIZE - size.x) / 2.0).floor(), at.y);
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                painter.image(
                    tex.id(),
                    Rect::from_min_size(min, size),
                    uv,
                    Color32::WHITE.gamma_multiply(alpha),
                );
            }
            None => {
                // `_draw_key_fallback`: a rounded square with a key drawn on it.
                let s = ITEM_KEY_SIZE;
                let r = Rect::from_min_size(at, vec2(s, s));
                let fade = |c: Color32| c.gamma_multiply(alpha);
                painter.rect(
                    r,
                    4.0,
                    fade(Color32::from_rgb(200, 160, 40)),
                    Stroke::new(1.0, fade(Color32::BLACK)),
                    egui::StrokeKind::Inside,
                );
                let white = Stroke::new(2.0, fade(Color32::WHITE));
                let mid = at.y + (s / 2.0).floor();
                painter.line_segment([pos2(at.x + 8.0, mid), pos2(at.x + s - 8.0, mid)], white);
                painter.circle_stroke(pos2(at.x + 10.0, mid), 6.0, white);
                painter.line_segment(
                    [pos2(at.x + s - 10.0, mid), pos2(at.x + s - 10.0, mid + 6.0)],
                    white,
                );
                painter.line_segment(
                    [pos2(at.x + s - 14.0, mid), pos2(at.x + s - 14.0, mid + 4.0)],
                    white,
                );
            }
        }
    }

    /// `_draw_hud`'s plain message: centred, 50 px below the middle, the
    /// key item it names under it.
    fn draw_message(&mut self, painter: &Painter, rect: Rect, root: &std::path::Path) {
        let font = msg_font();
        let (cx, cy) = (
            rect.left() + (rect.width() / 2.0).floor(),
            rect.top() + (rect.height() / 2.0).floor() + 50.0,
        );
        let message = self.message.clone();
        let tw = hud_text::advance(painter, font, &message);
        shadowed(
            painter,
            pos2(cx - (tw / 2.0).floor(), cy),
            &message,
            font,
            1.0,
        );
        if let Some(item) = self.item.clone() {
            // Under the text's ink.
            let below = cy + hud_text::ink_bottom(painter, font, &message) + 8.0;
            self.draw_item_key(
                painter,
                root,
                &item,
                pos2(cx - (ITEM_KEY_SIZE / 2.0).floor(), below),
                1.0,
            );
        }
    }

    /// `_draw_key_hint`: each key's cap with its word beside it, the pairs
    /// a wide gap apart, centred at the top or the bottom of the view.
    fn draw_key_hint(
        &mut self,
        painter: &Painter,
        rect: Rect,
        root: &std::path::Path,
        pairs: &[(&str, &str)],
        top: bool,
    ) {
        let font = msg_font();
        let m = font.metrics();
        let cap_h = (m.height() * 1.6).round();
        let space = (cap_h * 0.35).round();
        let gap = (rect.width() * 0.14).floor().max(cap_h * 3.0);
        let mut widths = [(0.0f32, 0.0f32); 4];
        let n = pairs.len().min(widths.len());
        for (k, (key, word)) in pairs.iter().take(n).enumerate() {
            widths[k] = (
                keycap_width(painter, key, cap_h),
                hud_text::advance(painter, font, word),
            );
        }
        let total: f32 = widths[..n].iter().map(|(c, w)| c + space + w).sum::<f32>()
            + gap * (n.saturating_sub(1)) as f32;
        let margin = HINT_MARGIN;
        let mut x = rect.left() + ((rect.width() - total) / 2.0).floor();
        let y = if top {
            rect.top() + margin
        } else {
            rect.top() + rect.height().floor() - margin - cap_h
        };
        let baseline = y + ((cap_h + m.ascent - m.descent) / 2.0).floor();
        for (k, (key, word)) in pairs.iter().take(n).enumerate() {
            let (cap_w, word_w) = widths[k];
            self.draw_keycap(
                painter,
                root,
                Rect::from_min_size(pos2(x, y), vec2(cap_w, cap_h)),
                key,
                1.0,
            );
            x += cap_w + space;
            shadowed(painter, pos2(x, baseline), word, font, 1.0);
            x += word_w + gap;
        }
    }
}

/// `_keycap_width(label, cap_h)`: a key's name widens it when it must.
fn keycap_width(painter: &Painter, label: &str, cap_h: f32) -> f32 {
    match label {
        "RMB" => cap_h,
        _ if label.eq_ignore_ascii_case("space") => (cap_h * SPACE_BAR).round(),
        _ => match text_width(painter, label, keycap_font(cap_h)) {
            w if w <= cap_h * 0.68 => cap_h,
            w => w + (cap_h * 0.5).round(),
        },
    }
}

/// `_keycap_font(cap_h)`: bold, 0.36 of the cap's height.
fn keycap_font(cap_h: f32) -> FontId {
    FontId::new(
        (cap_h * 0.36).round().max(8.0),
        FontFamily::Name("bold".into()),
    )
}

fn text_width(painter: &Painter, text: &str, font: FontId) -> f32 {
    painter.ctx().fonts_mut(|f| {
        f.layout_no_wrap(text.to_string(), font, Color32::WHITE)
            .size()
            .x
    })
}

/// Draw the right mouse button prompt as a small top-down mouse:
/// right button highlighted red, matching the in-world control artwork.
/// Its complete visible bounds stay inside the same cap-height slot used
/// by the existing keyboard-key pictures.
fn draw_mouse_button_icon(painter: &Painter, cap: Rect, alpha: f32) {
    let fade = |colour: Color32| colour.gamma_multiply(alpha);
    let h = cap.height();
    let body_h = h * 0.84;
    let body_w = body_h * 0.60;
    let centre = cap.center();
    let left = centre.x - body_w * 0.5;
    let right = centre.x + body_w * 0.5;
    let top = centre.y - body_h * 0.5;
    let bottom = centre.y + body_h * 0.5;
    let middle = top + body_h * 0.52;
    let radius = body_w * 0.5;
    let mouse = Rect::from_min_max(pos2(left, top), pos2(right, bottom));

    // Mouse shell and the red, rounded upper-right button.
    painter.rect_filled(mouse, radius, fade(Color32::from_rgb(76, 77, 79)));
    let mut red_button = Vec::with_capacity(12);
    red_button.push(pos2(centre.x, top));
    red_button.push(pos2(right - radius, top));
    for step in 0..=8 {
        let angle = -std::f32::consts::FRAC_PI_2 + std::f32::consts::FRAC_PI_2 * step as f32 / 8.0;
        red_button.push(pos2(
            right - radius + radius * angle.cos(),
            top + radius + radius * angle.sin(),
        ));
    }
    red_button.push(pos2(right, middle));
    red_button.push(pos2(centre.x, middle));
    painter.add(egui::Shape::convex_polygon(
        red_button,
        fade(Color32::from_rgb(226, 35, 30)),
        Stroke::NONE,
    ));

    let seam = Stroke::new((h * 0.045).max(1.0), fade(Color32::from_rgb(235, 235, 235)));
    painter.line_segment([pos2(left, middle), pos2(right, middle)], seam);
    painter.line_segment([pos2(centre.x, top), pos2(centre.x, middle)], seam);

    // Scroll wheel, centred on the split between the buttons.
    let wheel = Rect::from_center_size(
        pos2(centre.x, top + body_h * 0.25),
        vec2(body_w * 0.17, body_h * 0.27),
    );
    painter.rect_filled(
        wheel,
        wheel.width() * 0.45,
        fade(Color32::from_rgb(150, 151, 153)),
    );
    painter.rect_stroke(
        wheel,
        wheel.width() * 0.45,
        Stroke::new((h * 0.025).max(0.8), fade(Color32::from_rgb(235, 235, 235))),
        egui::StrokeKind::Inside,
    );

    // Three short click rays, kept within the original key-image footprint.
    let rays = Stroke::new((h * 0.055).max(1.0), fade(Color32::from_rgb(70, 70, 72)));
    painter.line_segment(
        [
            pos2(right + h * 0.025, top + h * 0.08),
            pos2(right + h * 0.15, top - h * 0.015),
        ],
        rays,
    );
    painter.line_segment(
        [
            pos2(right + h * 0.09, top + h * 0.25),
            pos2(right + h * 0.23, top + h * 0.16),
        ],
        rays,
    );
    painter.line_segment(
        [
            pos2(right + h * 0.10, top + h * 0.43),
            pos2(right + h * 0.23, top + h * 0.43),
        ],
        rays,
    );

    painter.rect_stroke(
        mouse,
        radius,
        Stroke::new((h * 0.025).max(0.8), fade(Color32::from_rgb(52, 52, 54))),
        egui::StrokeKind::Inside,
    );
}

/// HUD text at its baseline `at`: grey, with a black shadow two pixels
/// down and right.
fn shadowed(painter: &Painter, at: egui::Pos2, text: &str, font: Font, alpha: f32) {
    hud_text::shadowed(
        painter,
        at,
        2.0,
        text,
        font,
        Color32::BLACK.gamma_multiply(alpha),
        GREY.gamma_multiply(alpha),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `KEY_PROMPT`: a key of one to eight characters in brackets first.
    #[test]
    fn key_prompts_are_split() {
        assert_eq!(split_key_prompt("[RMB] Open"), Some(("RMB", "Open")));
        assert_eq!(
            split_key_prompt("  [F11]   Toggle Renderer "),
            Some(("F11", "Toggle Renderer"))
        );
        assert_eq!(split_key_prompt("[ESC]"), Some(("ESC", "")));
        assert_eq!(split_key_prompt("Locked"), None);
        assert_eq!(split_key_prompt("[] x"), None);
        assert_eq!(split_key_prompt("[TOOLONGKEY] x"), None);
        assert_eq!(split_key_prompt("Need [RMB]"), None);
    }

    /// A key bound to use takes the mouse's place in every use prompt.
    #[test]
    fn a_bound_key_is_shown_for_use() {
        let mut hud = KeyHud::default();
        hud.read("[RMB] Pick up", None, None);
        assert_eq!(hud.prompt(), Some(("RMB", "Pick up")));
        for key in ["E", "F5", "Backspace", "Ctrl+Shift+K"] {
            hud.name_use(Some(key));
            hud.read("[RMB] Pick up", None, None);
            assert_eq!(hud.prompt(), Some((key, "Pick up")));
            hud.read("", None, Some("Use"));
            assert_eq!(hud.prompt(), Some((key, "Use")));
        }
        hud.name_use(None);
        hud.read("[RMB] Drop", None, None);
        assert_eq!(hud.prompt(), Some(("RMB", "Drop")));
    }

    /// `prompt_place`: top unless it says bottom or off.
    #[test]
    fn prompt_place_reads_the_setting() {
        assert_eq!(PromptPlace::parse(None), PromptPlace::Top);
        assert_eq!(PromptPlace::parse(Some(" Bottom ")), PromptPlace::Bottom);
        assert_eq!(PromptPlace::parse(Some("off")), PromptPlace::Off);
        assert_eq!(PromptPlace::parse(Some("sideways")), PromptPlace::Top);
    }

    /// One blank key carries every name: there is no picture for each.
    #[test]
    fn every_key_is_the_blank_one_with_its_name_on_it() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &root, 9.0);
        let mut hud = KeyHud::default();
        for (label, square) in [("E", true), ("F11", true), ("ESC", true), ("Space", false), ("Ctrl+K", false)] {
            let mut out = ctx.run_ui(Default::default(), |ui| {
                let w = keycap_width(ui.painter(), label, 40.0);
                assert_eq!(w == 40.0, square, "{label} is {w} wide");
                let cap = Rect::from_min_size(pos2(50.0, 50.0), vec2(w, 40.0));
                hud.draw_keycap(ui.painter(), &root, cap, label, 1.0);
            });
            out.textures_delta.clear();
            let written = out.shapes.iter().any(|s| match &s.shape {
                egui::Shape::Text(t) => t.galley.text() == label,
                _ => false,
            });
            assert!(written, "{label}");
        }
        assert_eq!(hud.images.len(), 1, "one picture for all of them");
        assert!(hud.images[BLANK_KEY].is_some(), "and it loads");
    }

    /// A tip names a key; anything else is refused.
    #[test]
    fn tips_need_a_key() {
        let mut hud = KeyHud::default();
        assert!(hud.show_tip("[F11] Toggle Renderer"));
        assert!(!hud.show_tip("no key here"));
        // Just shown: barely there (it fades in over KEY_TIP_FADE).
        if let Some((p, alpha)) = hud.tip_now(Instant::now()) {
            assert_eq!(
                (p.key.as_str(), p.action.as_str()),
                ("F11", "Toggle Renderer")
            );
            assert!(alpha < 0.05, "{alpha}");
        }
        let started = Instant::now() - std::time::Duration::from_secs_f32(3.0);
        hud.tip = Some(("F11".into(), "Toggle Renderer".into(), started));
        assert_eq!(
            hud.tip_now(Instant::now()).map(|(_, a)| a),
            Some(1.0),
            "fully shown mid-way"
        );
        hud.tip = Some((
            "F11".into(),
            "x".into(),
            Instant::now() - std::time::Duration::from_secs_f32(7.0),
        ));
        assert!(
            hud.tip_now(Instant::now()).is_none() && hud.tip.is_none(),
            "gone after six seconds"
        );
    }
}

#[cfg(test)]
mod zz_picture {
    use super::*;
    #[test]
    fn zz_draw() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &root, 9.0);
        let mut hud = KeyHud::default();
        let (w, h) = (980usize, 420usize);
        let mut tex: HashMap<egui::TextureId, egui::ColorImage> = HashMap::new();
        let mut last = None;
        for _ in 0..2 {
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(w as f32, h as f32))), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let p = ui.painter().clone();
                let rows = [("RMB", "Pick up"), ("E", "Pick up"), ("F", "Open"), ("Space", "Use"), ("Shift", "Drop"), ("Backspace", "Use"), ("Ctrl+K", "Call lift"), ("F12", "Use")];
                for (i, (k, a)) in rows.iter().enumerate() {
                    let r = Rect::from_min_size(pos2((i % 2) as f32 * 490., (i / 2) as f32 * 100. - 50.), vec2(490., 125.));
                    hud.draw_key_prompt(&p, r, &root, &Prompt { key: k.to_string(), action: a.to_string(), item: None }, 1.0);
                }
            });
            for (id, all) in &out.textures_delta.set { for d in all.iter() {
                let egui::ImageData::Color(img) = &d.image;
                match d.pos {
                    None => { tex.insert(*id, egui::ColorImage::clone(img)); }
                    Some([x0, y0]) => { let t = tex.get_mut(id).unwrap(); for y in 0..img.size()[1] { for x in 0..img.size()[0] { let tw = t.size()[0]; let _ = tw; t[(x0 + x, y0 + y)] = img[(x, y)]; } } }
                }
            }
            }
            out.textures_delta.clear();
            last = Some(ctx.tessellate(out.shapes, out.pixels_per_point));
        }
        println!("BLANK {:?} {:?}", hud.images.iter().map(|(k, v)| (k, v.as_ref().map(|t| t.id()))).collect::<Vec<_>>(), tex.iter().map(|(k, v)| (*k, v.size(), v.pixels().len())).collect::<Vec<_>>());
        let mut px = vec![[70f32, 110., 90.]; w * h];
        for c in last.unwrap() {
            let egui::epaint::Primitive::Mesh(m) = c.primitive else { continue };
            let t = &tex[&m.texture_id];
            for i in m.indices.chunks(3) {
                let v: Vec<_> = i.iter().map(|k| m.vertices[*k as usize]).collect();
                let e = |a: egui::Pos2, b: egui::Pos2, x: f32, y: f32| (b.x - a.x) * (y - a.y) - (b.y - a.y) * (x - a.x);
                let area = e(v[0].pos, v[1].pos, v[2].pos.x, v[2].pos.y);
                if area == 0. { continue; }
                let lo = |f: fn(f32, f32) -> f32, g: fn(&egui::epaint::Vertex) -> f32| f(f(g(&v[0]), g(&v[1])), g(&v[2]));
                let (x0, x1, y0, y1) = (lo(f32::min, |v| v.pos.x), lo(f32::max, |v| v.pos.x), lo(f32::min, |v| v.pos.y), lo(f32::max, |v| v.pos.y));
                for y in y0.max(0.) as usize..(y1.ceil() as usize).min(h) { for x in x0.max(0.) as usize..(x1.ceil() as usize).min(w) {
                    let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
                    let b = [e(v[1].pos, v[2].pos, fx, fy) / area, e(v[2].pos, v[0].pos, fx, fy) / area, e(v[0].pos, v[1].pos, fx, fy) / area];
                    if b.iter().any(|b| *b < 0.) || (b.contains(&0.) && area < 0.) { continue; }
                    let mut uv = [0f32; 2]; let mut col = [0f32; 4];
                    for k in 0..3 { uv[0] += v[k].uv.x * b[k]; uv[1] += v[k].uv.y * b[k]; for (n, c) in v[k].color.to_array().iter().enumerate() { col[n] += *c as f32 / 255. * b[k]; } }
                    let (sx, sy) = (uv[0] * t.size()[0] as f32 - 0.5, uv[1] * t.size()[1] as f32 - 0.5);
                    let mut s = [0f32; 4];
                    for (ox, oy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let (gx, gy) = (sx.floor() + ox as f32, sy.floor() + oy as f32);
                        let wgt = (1. - (sx - gx).abs()) * (1. - (sy - gy).abs());
                        let q = t[(gx.clamp(0., t.size()[0] as f32 - 1.) as usize, gy.clamp(0., t.size()[1] as f32 - 1.) as usize)].to_array();
                        for n in 0..4 { s[n] += q[n] as f32 * wgt; }
                    }
                    let a = s[3] / 255. * col[3]; let p = &mut px[y * w + x];
                    for n in 0..3 { p[n] = s[n] * col[n] + p[n] * (1. - a); }
                } }
            }
        }
        let bytes: Vec<u8> = px.iter().flatten().map(|c| c.clamp(0., 255.) as u8).collect();
        std::fs::write("/tmp/claude-0/s/828829404930/scratchpad/keys/hud.rgb", bytes).unwrap();
    }
}

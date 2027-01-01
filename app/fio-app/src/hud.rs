//! Play's HUD: health, armour and ammo in the `[Display]` HUD styles, the
//! weapon in hand drawn with its switch and lower offset and its muzzle
//! flash, the crosshair, the slot-key flash of the item, collected keys,
//! the shown logic_timer, damage direction indicators, the death screen,
//! the level-complete screen and the FPS counter.
//!
//! Python reference: `engine/view_hud.py` (`_draw_hud`, `_count_fonts_for`,
//! `_hud_count_baseline`, `_hud_health_point_size`, `_hud_stat_lines`,
//! `_weapon_switch_alpha`, `_hud_corner_layout`, `_draw_item_icon`,
//! `_draw_key_fallback`, `screen_timer_shown`, `screen_timer_look`,
//! `_draw_screen_timer`, `damage_bearing`, `damage_edge_point`,
//! `_draw_damage_indicators`, `_draw_death_screen`,
//! `_draw_level_complete_overlay`, `_draw_fps_counter`, `set_hud_style`,
//! `set_hud_opacity`, `set_hud_fade_enabled`, `_reload_hud_settings`),
//! `engine/logic_render.py` (`update_hud_health_alpha`: the health count's
//! damage fade; the cinematic fade of `hud_alpha`; `DAMAGE_MARK_TIME`),
//! `engine/qt_game_view.py` (`_draw_frame`'s `_cached_*` reads, the
//! muzzle flash's three frames, the overlay order) and `engine/sysmon.py`
//! (the FPS: frames shown in the last second).
//!
//! It is an egui overlay over the Play view, so it is the same in both
//! renderers. The session's state comes in at each hand-off
//! ([`PlayHud::read`], `fio_sim::hud::Hud`); pictures are decoded and
//! scaled once per size and kept; a frame draws from what is kept.
//!
//! Only First Person draws the gun. Third Person's crosshair is where the
//! player's aim meets the world ([`View::aim`]); Overhead has none, and
//! keeps the held item's icon in the corner, as Python's does.

use std::collections::HashMap;

use fio_sim::play_camera::CameraMode;
use std::time::Instant;

use egui::{
    pos2, vec2, Color32, ColorImage, Mesh, Painter, Pos2, Rect, Shape, Stroke, TextureHandle,
};

use crate::hud_text::{self, Face, Font};
use crate::view_messages::Messages;

/// `WEAPON_SWITCH_FADE_IN`, `_HOLD`, `_FADE_OUT`.
const SWITCH_FADE_IN: f64 = 0.08;
const SWITCH_HOLD: f64 = 0.35;
const SWITCH_FADE_OUT: f64 = 0.15;
/// `HUD_CORNER_ICON`, `HUD_CORNER_GAP`, `HUD_KEY_STEP`.
const CORNER_ICON: i32 = 100;
const CORNER_GAP: i32 = 15;
const KEY_STEP: i32 = 40;
/// `SCREEN_TIMER_FADE`, `_PULSE`, `_RISE`, `_FALL`.
const TIMER_FADE: f64 = 1.0;
const TIMER_PULSE: f64 = 1.6;
const TIMER_RISE: f64 = 0.12;
const TIMER_FALL: f64 = 0.5;
/// `DAMAGE_ARC_SPAN` (degrees), `_OPACITY`, `_RADIUS`, `_WIDTH`, `_COLOUR`.
const ARC_SPAN: f64 = 34.0;
const ARC_OPACITY: f64 = 0.55;
const ARC_RADIUS: f64 = 0.46;
const ARC_WIDTH: f64 = 0.030;
const ARC_COLOUR: [u8; 3] = [225, 24, 24];
/// `LogicRender.DAMAGE_MARK_TIME`.
const DAMAGE_MARK_TIME: f64 = 1.6;
/// `_muzzle_flash_duration_frames`.
const MUZZLE_FLASH_FRAMES: u32 = 3;
/// `hud_margin`.
const HUD_MARGIN: f32 = 20.0;

const ORANGE: Color32 = Color32::from_rgb(179, 75, 0);
const AMMO_GREEN: Color32 = Color32::from_rgb(0x0b, 0x45, 0x19);
const COUNT_SHADOW: Color32 = Color32::from_rgba_premultiplied(0, 0, 0, 85);
const GREY: Color32 = Color32::from_gray(200);

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

/// The HUD's look: `[Display]` settings and the console's runtime style.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Look {
    /// `_hud_style`: 0 hidden, 1 Rushford (the default), 2 O.K. Retro,
    /// 3 HornetDisplay (compact, white), 4 LCD or a font of the console's.
    pub style: u8,
    /// `_hud_font_override`: style 4's font (a style's face).
    pub font: Option<u8>,
    /// `_hud_opacity`, 0..100.
    pub opacity: f64,
    /// `_hud_fade_enabled`.
    pub fade: bool,
    /// `_hud_runtime_visible`: set by `hudstyle` (None: `show_hud` decides).
    pub runtime_visible: Option<bool>,
    /// `[Display] show_hud`.
    pub show_hud: bool,
    /// `[Display] show_fps`.
    pub show_fps: bool,
    /// `[Display] damage_indicators`.
    pub damage_indicators: bool,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            style: 1,
            font: None,
            opacity: 100.0,
            fade: true,
            runtime_visible: None,
            show_hud: true,
            show_fps: false,
            damage_indicators: true,
        }
    }
}

/// `config.getboolean(section, key, fallback)`.
pub(crate) fn ini_bool(ini: &str, section: &str, key: &str, fallback: bool) -> bool {
    fio_app::settings::get_ini(ini, section, key)
        .and_then(|v| fio_app::settings::parse_bool(&v))
        .unwrap_or(fallback)
}

impl Look {
    /// `_reload_hud_settings` and the per-frame `[Display]` reads: the
    /// style back to 1 and no console font (runtime-only), opacity and fade
    /// from settings.ini.
    pub(crate) fn from_ini(ini: &str) -> Look {
        let opacity = fio_app::settings::get_ini(ini, "Display", "hudopacity")
            .and_then(|v| v.trim().parse::<f64>().ok())
            .filter(|v| v.is_finite())
            .unwrap_or(100.0)
            .clamp(0.0, 100.0);
        Look {
            style: 1,
            font: None,
            opacity,
            fade: ini_bool(ini, "Display", "hudfade", true),
            runtime_visible: None,
            show_hud: ini_bool(ini, "Display", "show_hud", true),
            show_fps: ini_bool(ini, "Display", "show_fps", false),
            damage_indicators: ini_bool(ini, "Display", "damage_indicators", true),
        }
    }

    /// The face the counts are set in (`_current_hud_font_family`).
    fn status_face(&self) -> Face {
        Face::Hud(self.font.unwrap_or(if (1..=4).contains(&self.style) {
            self.style
        } else {
            1
        }))
    }

    /// Whether the HUD is drawn (`_hud_style != 0 and _hud_visible`).
    fn visible(&self) -> bool {
        self.style != 0 && self.runtime_visible.unwrap_or(self.show_hud)
    }
}

/// `_resolve_hud_font_family(selector)`: one of the bundled HUD fonts by
/// file name, stem or family (case ignored), as its style's face. Python
/// also loads any other `.ttf` / `.otf` under `assets/fonts`; Rust knows
/// the bundled four.
pub(crate) fn resolve_font(selector: &str) -> Option<u8> {
    let s = selector
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .to_lowercase();
    if s.is_empty() {
        return None;
    }
    const FAMILIES: [&str; 4] = [
        "rushford clean",
        "o.k. retro",
        "hornet display",
        "lcd at&t phone time/date",
    ];
    for (k, (style, file)) in hud_text::HUD_FONT_FILES.iter().enumerate() {
        let stem = file
            .rsplit_once('.')
            .map_or(*file, |(a, _)| a)
            .to_lowercase();
        if s == file.to_lowercase() || s == stem || s == FAMILIES[k] {
            return Some(*style);
        }
    }
    None
}

// ---------------------------------------------------------------------------
// The maths (Python's static functions)
// ---------------------------------------------------------------------------

/// `_hud_health_point_size(style, viewport_height)`.
pub(crate) fn health_point_size(style: u8, viewport_height: i32) -> i32 {
    match style {
        3 => 24,
        2 => ((viewport_height as f64 * 0.065) as i32).clamp(32, 52),
        _ => ((viewport_height as f64 * 0.085) as i32).clamp(42, 68),
    }
}

/// The ammo line's size (`_count_fonts_for`).
fn ammo_point_size(style: u8, viewport_height: i32) -> i32 {
    if style == 3 {
        24
    } else {
        ((viewport_height as f64 * 0.045) as i32).clamp(22, 36)
    }
}

/// `_hud_stat_lines(style, weapon, ammo, armor)`: `weapon` is
/// `(fires, ammo_per_shot)` of the item in hand.
pub(crate) fn stat_lines(
    style: u8,
    weapon: Option<(bool, i64)>,
    ammo: i64,
    armor: f64,
) -> Vec<String> {
    let mut stats = Vec::new();
    if let Some((true, per_shot)) = weapon {
        stats.push(if per_shot == 0 {
            "\u{221e}".to_string()
        } else {
            ammo.max(0).to_string()
        });
    }
    if armor > 0.0 {
        stats.push((armor as i64).to_string());
    }
    if matches!(style, 2 | 3) && !stats.is_empty() {
        return vec![stats.join("  ")];
    }
    stats
}

/// `_weapon_switch_alpha(elapsed)`.
pub(crate) fn weapon_switch_alpha(elapsed: f64) -> f64 {
    if elapsed < 0.0 {
        return 0.0;
    }
    if elapsed < SWITCH_FADE_IN {
        return elapsed / SWITCH_FADE_IN;
    }
    let e = elapsed - SWITCH_FADE_IN;
    if e < SWITCH_HOLD {
        return 1.0;
    }
    (1.0 - (e - SWITCH_HOLD) / SWITCH_FADE_OUT).max(0.0)
}

/// `_hud_corner_layout`: `(item rect, key rects)` as `[x, y, w, h]`.
pub(crate) fn corner_layout(
    w: i32,
    h: i32,
    margin: i32,
    item_shown: bool,
    keys: usize,
) -> (Option<[i32; 4]>, Vec<[i32; 4]>) {
    let size = CORNER_ICON;
    let mut right = w - margin;
    let y = h - margin - size;
    let item = item_shown.then_some([right - size, y, size, size]);
    if let Some(i) = item {
        right = i[0] - CORNER_GAP;
    }
    let keys = (0..keys as i32)
        .map(|i| [right - size - i * KEY_STEP, y, size, size])
        .collect();
    (item, keys)
}

/// `screen_timer_look(elapsed, last_fire)`: the clock's text and scale.
pub(crate) fn screen_timer_look(elapsed: f64, last_fire: f64) -> (String, f64) {
    let whole = elapsed as i64;
    let text = format!("{}:{:02}", whole.div_euclid(60), whole.rem_euclid(60));
    let mut scale = 1.0;
    let into = elapsed - last_fire;
    if last_fire >= 0.0 && (0.0..TIMER_RISE + TIMER_FALL).contains(&into) {
        let grow = TIMER_PULSE - 1.0;
        if into < TIMER_RISE {
            let t = into / TIMER_RISE;
            scale = 1.0 + grow * (1.0 - (1.0 - t) * (1.0 - t));
        } else {
            let t = (into - TIMER_RISE) / TIMER_FALL;
            scale = 1.0 + grow * (1.0 - t * t * (3.0 - 2.0 * t));
        }
    }
    (text, scale)
}

/// `damage_bearing(view, player_pos, source)` with the view's rotation
/// given as its right, up and forward axes: radians clockwise from up, or
/// None when the source is on the player.
pub(crate) fn damage_bearing(
    right: [f64; 3],
    up: [f64; 3],
    forward: [f64; 3],
    player: [f64; 3],
    source: [f64; 3],
) -> Option<f64> {
    let dx = source[0] - player[0];
    let dz = source[2] - player[2];
    if dx * dx + dz * dz < 1.0 {
        return None;
    }
    // The view matrix's rows are right, up and -forward.
    let vx = right[0] * dx + right[2] * dz;
    let vy = up[0] * dx + up[2] * dz;
    let vz = -(forward[0] * dx + forward[2] * dz);
    Some(vx.atan2(vy - vz))
}

/// `damage_edge_point(bearing, width, height, margin)`.
pub(crate) fn damage_edge_point(bearing: f64, width: f64, height: f64, margin: f64) -> (f64, f64) {
    let (dx, dy) = (bearing.sin(), -bearing.cos());
    let half_w = (width / 2.0 - margin).max(1.0);
    let half_h = (height / 2.0 - margin).max(1.0);
    let rx = if dx.abs() > 1e-9 {
        half_w / dx.abs()
    } else {
        f64::INFINITY
    };
    let ry = if dy.abs() > 1e-9 {
        half_h / dy.abs()
    } else {
        f64::INFINITY
    };
    let reach = rx.min(ry);
    (dx * reach, dy * reach)
}

// ---------------------------------------------------------------------------
// Fades
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Idle,
    In,
    Out,
}

/// `update_hud_health_alpha`: the health count rests at half opacity,
/// swells to full over 1.5 s when health changes and settles back over 4.
#[derive(Clone, Debug)]
pub(crate) struct HealthFade {
    pub enabled: bool,
    alpha: f64,
    last: Option<f64>,
    started: Option<f64>,
    from: f64,
    phase: Phase,
}

const FADE_IN: f64 = 1.5;
const FADE_OUT: f64 = 4.0;

impl Default for HealthFade {
    fn default() -> Self {
        HealthFade {
            enabled: true,
            alpha: 0.5,
            last: None,
            started: None,
            from: 0.5,
            phase: Phase::Idle,
        }
    }
}

impl HealthFade {
    /// `set_hud_fade_enabled`.
    pub(crate) fn set_enabled(&mut self, enabled: bool, health: f64) {
        if enabled == self.enabled {
            return;
        }
        self.enabled = enabled;
        self.alpha = if enabled { 0.5 } else { 1.0 };
        self.started = None;
        self.from = self.alpha;
        self.phase = Phase::Idle;
        self.last = Some(health);
    }

    fn sample(&mut self, at: f64) -> f64 {
        let out_elapsed = match self.phase {
            Phase::In => {
                let Some(started) = self.started else {
                    self.alpha = 1.0;
                    self.from = 1.0;
                    self.started = Some(at);
                    self.phase = Phase::Out;
                    return self.alpha;
                };
                let elapsed = (at - started).max(0.0);
                if elapsed + 1e-12 < FADE_IN {
                    self.alpha = self.from + (1.0 - self.from) * (elapsed / FADE_IN);
                    return self.alpha;
                }
                self.alpha = 1.0;
                self.from = 1.0;
                self.phase = Phase::Out;
                elapsed - FADE_IN
            }
            Phase::Out => {
                let Some(started) = self.started else {
                    self.alpha = 0.5;
                    self.phase = Phase::Idle;
                    return self.alpha;
                };
                (at - started - FADE_IN).max(0.0)
            }
            Phase::Idle => {
                self.alpha = 0.5;
                return self.alpha;
            }
        };
        if out_elapsed + 1e-12 >= FADE_OUT {
            self.alpha = 0.5;
            self.started = None;
            self.phase = Phase::Idle;
            return self.alpha;
        }
        let t = (out_elapsed / FADE_OUT).clamp(0.0, 1.0);
        self.alpha = 1.0 - 0.5 * t;
        self.alpha
    }

    /// The alpha at `now` for `health`.
    pub(crate) fn update(&mut self, health: f64, now: f64) -> f64 {
        if !self.enabled {
            *self = HealthFade {
                enabled: false,
                alpha: 1.0,
                last: Some(health),
                started: None,
                from: 1.0,
                phase: Phase::Idle,
            };
            return 1.0;
        }
        match self.last {
            Some(last) if health != last => {
                self.sample(now);
                self.last = Some(health);
                self.started = Some(now);
                self.from = self.alpha;
                self.phase = Phase::In;
            }
            None => self.last = Some(health),
            _ => {}
        }
        self.sample(now)
    }
}

/// The whole HUD's fade after a LogicCamera gives the view back (four
/// seconds), and none while one runs.
#[derive(Clone, Debug, Default)]
pub(crate) struct CinematicFade {
    last_active: bool,
    started: Option<f64>,
}

impl CinematicFade {
    pub(crate) fn update(&mut self, active: bool, now: f64) -> f64 {
        if active {
            self.last_active = true;
            self.started = None;
            0.0
        } else if self.last_active {
            self.last_active = false;
            self.started = Some(now);
            0.0
        } else if let Some(s) = self.started {
            let a = ((now - s) / 4.0).clamp(0.0, 1.0);
            if a >= 1.0 {
                self.started = None;
            }
            a
        } else {
            1.0
        }
    }
}

/// `screen_timer_shown`: the shown timer fading in and out, its elapsed
/// time carried on smoothly (at most 0.2 s) between the ticks.
#[derive(Clone, Debug, Default)]
pub(crate) struct TimerFade {
    at: Option<f64>,
    alpha: f64,
    held: Option<(f64, f64, String)>,
    seen: Option<(f64, f64)>,
}

impl TimerFade {
    /// `(elapsed, last_fire, line, opacity)` to draw at `now`.
    pub(crate) fn shown(
        &mut self,
        timer: Option<&(f64, f64, String)>,
        now: f64,
    ) -> Option<(f64, f64, String, f64)> {
        let last = self.at.replace(now);
        let step = last.map_or(0.0, |l| (now - l).clamp(0.0, 0.25)) / TIMER_FADE;
        let (timer, elapsed) = match timer {
            Some(t) => {
                self.held = Some(t.clone());
                self.alpha = (self.alpha + step).min(1.0);
                let seen = match self.seen {
                    Some(s) if s.0 == t.0 => s,
                    _ => {
                        self.seen = Some((t.0, now));
                        (t.0, now)
                    }
                };
                (t.clone(), t.0 + (now - seen.1).clamp(0.0, 0.2))
            }
            None => {
                self.alpha = (self.alpha - step).max(0.0);
                match self.held.clone() {
                    Some(t) if self.alpha > 0.0 => {
                        let e = t.0;
                        (t, e)
                    }
                    _ => {
                        self.alpha = 0.0;
                        self.held = None;
                        self.seen = None;
                        return None;
                    }
                }
            }
        };
        Some((elapsed, timer.1, timer.2, self.alpha))
    }
}

// ---------------------------------------------------------------------------
// Pictures
// ---------------------------------------------------------------------------

/// Downscale (or upscale) `src` to `w`x`h` by area averaging over
/// premultiplied colour, as `QPixmap::scaled(..., SmoothTransformation)`.
pub(crate) fn scale_smooth(src: &ColorImage, w: usize, h: usize) -> ColorImage {
    let [sw, sh] = src.resolution();
    let (w, h) = (w.max(1), h.max(1));
    if sw == 0 || sh == 0 {
        return ColorImage::filled([w, h], Color32::TRANSPARENT);
    }
    let fx = sw as f64 / w as f64;
    let fy = sh as f64 / h as f64;
    let mut out = Vec::with_capacity(w * h);
    for y in 0..h {
        let (y0, y1) = (y as f64 * fy, (y + 1) as f64 * fy);
        for x in 0..w {
            let (x0, x1) = (x as f64 * fx, (x + 1) as f64 * fx);
            // Upscaling: bilinear about the pixel centre.
            if fx < 1.0 || fy < 1.0 {
                let cx = ((x as f64 + 0.5) * fx - 0.5).clamp(0.0, (sw - 1) as f64);
                let cy = ((y as f64 + 0.5) * fy - 0.5).clamp(0.0, (sh - 1) as f64);
                let (ix, iy) = (cx.floor() as usize, cy.floor() as usize);
                let (ax, ay) = (cx - ix as f64, cy - iy as f64);
                let (jx, jy) = ((ix + 1).min(sw - 1), (iy + 1).min(sh - 1));
                let p = |x: usize, y: usize| src.pixels()[y * sw + x].to_array().map(|v| v as f64);
                let (a, b, c, d) = (p(ix, iy), p(jx, iy), p(ix, jy), p(jx, jy));
                let v: [f64; 4] = std::array::from_fn(|k| {
                    (a[k] * (1.0 - ax) + b[k] * ax) * (1.0 - ay)
                        + (c[k] * (1.0 - ax) + d[k] * ax) * ay
                });
                out.push(Color32::from_rgba_premultiplied(
                    v[0].round() as u8,
                    v[1].round() as u8,
                    v[2].round() as u8,
                    v[3].round() as u8,
                ));
                continue;
            }
            let mut acc = [0.0f64; 4];
            let mut area = 0.0;
            let mut sy = y0.floor() as usize;
            while (sy as f64) < y1 && sy < sh {
                let wy = (y1.min(sy as f64 + 1.0) - y0.max(sy as f64)).max(0.0);
                let mut sx = x0.floor() as usize;
                while (sx as f64) < x1 && sx < sw {
                    let wx = (x1.min(sx as f64 + 1.0) - x0.max(sx as f64)).max(0.0);
                    let wgt = wx * wy;
                    let c = src.pixels()[sy * sw + sx].to_array();
                    for k in 0..4 {
                        acc[k] += c[k] as f64 * wgt;
                    }
                    area += wgt;
                    sx += 1;
                }
                sy += 1;
            }
            let v = acc.map(|a| (a / area.max(1e-12)).round().clamp(0.0, 255.0) as u8);
            out.push(Color32::from_rgba_premultiplied(v[0], v[1], v[2], v[3]));
        }
    }
    ColorImage::new([w, h], out)
}

/// `QSize(w, h).scaled(tw, th, Qt::KeepAspectRatio)`.
pub(crate) fn keep_aspect(w: i64, h: i64, tw: i64, th: i64) -> (i64, i64) {
    if w <= 0 || h <= 0 {
        return (tw, th);
    }
    let rw = th * w / h;
    if rw <= tw {
        (rw, th)
    } else {
        (tw, tw * h / w)
    }
}

/// Pictures read once, scaled once per size.
#[derive(Default)]
struct Pictures {
    assets: Option<fio_sim::assets::Assets>,
    decoded: HashMap<String, Option<ColorImage>>,
    scaled: HashMap<(String, usize, usize), TextureHandle>,
}

impl Pictures {
    fn source(&mut self, root: &std::path::Path, path: &str) -> Option<&ColorImage> {
        if !self.decoded.contains_key(path) {
            let assets = self
                .assets
                .get_or_insert_with(|| fio_sim::assets::Assets::new(root));
            let img = if path.is_empty() {
                None
            } else {
                assets
                    .bytes(path)
                    .and_then(|b| crate::settings_ui::png_rgba(&b))
            };
            self.decoded.insert(path.to_string(), img);
        }
        self.decoded.get(path).and_then(Option::as_ref)
    }

    /// The source size of `path`'s picture.
    fn size(&mut self, root: &std::path::Path, path: &str) -> Option<[usize; 2]> {
        self.source(root, path).map(|i| i.resolution())
    }

    /// `path`'s picture at `w`x`h`.
    fn at(
        &mut self,
        ctx: &egui::Context,
        root: &std::path::Path,
        path: &str,
        w: usize,
        h: usize,
    ) -> Option<TextureHandle> {
        let key = (path.to_string(), w, h);
        if let Some(t) = self.scaled.get(&key) {
            return Some(t.clone());
        }
        let img = scale_smooth(self.source(root, path)?, w, h);
        let t = ctx.load_texture(
            format!("hud:{path}:{w}x{h}"),
            img,
            egui::TextureOptions::NEAREST,
        );
        self.scaled.insert(key, t.clone());
        Some(t)
    }
}

impl Pictures {
    /// `path`'s picture so much smaller, for one that is turned and moves;
    /// `light` is added to what is under it, black being none.
    fn soft(
        &mut self,
        ctx: &egui::Context,
        root: &std::path::Path,
        path: &str,
        smaller: f32,
        light: bool,
    ) -> Option<TextureHandle> {
        let [w, h] = self
            .size(root, path)?
            .map(|n| ((n as f32 * smaller).round() as usize).max(1));
        let key = (format!("{path} soft"), w, h);
        if let Some(t) = self.scaled.get(&key) {
            return Some(t.clone());
        }
        let mut img = scale_smooth(self.source(root, path)?, w, h);
        if light {
            let add = |p: &Color32| Color32::from_rgba_premultiplied(p.r(), p.g(), p.b(), 0);
            img = ColorImage::new([w, h], img.pixels().iter().map(add).collect());
        }
        let t = ctx.load_texture(format!("hud:{}", key.0), img, egui::TextureOptions::LINEAR);
        self.scaled.insert(key, t.clone());
        Some(t)
    }
}

/// The connection is stuck: four bars, struck through, below where the FPS
/// are.
fn draw_stuck(painter: &Painter, rect: Rect) {
    let at = Rect::from_min_size(
        fps_box(rect).right_bottom() + vec2(-34.0, 8.0),
        vec2(34.0, 26.0),
    );
    painter.rect_filled(at, 0.0, Color32::from_black_alpha(128));
    let r = at.shrink(5.0);
    for n in 0..4 {
        let x = r.left() + n as f32 * 6.0;
        let top = r.bottom() - 4.0 * (n + 1) as f32;
        let bar = Rect::from_min_max(pos2(x, top), pos2(x + 4.0, r.bottom()));
        painter.rect_filled(bar, 0.0, Color32::from_white_alpha(200));
    }
    let red = egui::Stroke::new(2.5, Color32::from_rgb(230, 60, 50));
    painter.line_segment([r.left_top(), r.right_bottom()], red);
}

fn draw_texture(painter: &Painter, tex: &TextureHandle, min: Pos2, size: egui::Vec2) {
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.image(tex.id(), Rect::from_min_size(min, size), uv, Color32::WHITE);
}

// ---------------------------------------------------------------------------
// The HUD
// ---------------------------------------------------------------------------

/// What the HUD draws of an item (`Item` of the session's registry).
#[derive(Clone, Debug, Default)]
struct ItemLook {
    hud_sprite: String,
    hud_align: String,
    hud_height: f64,
    world_sprite: String,
    /// `(fires, ammo_per_shot)` of a weapon.
    weapon: Option<(bool, i64)>,
    muzzle_flash: String,
}

impl ItemLook {
    /// A cigarette: what it does is be smoked (`smoking.rs`).
    fn smokes(&self) -> bool {
        self.hud_sprite == crate::smoking::PICTURE && self.weapon.is_some_and(|w| !w.0)
    }
}

/// The console pick's label over the paused Play view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConsolePickLabel {
    pub(crate) name: String,
    pub(crate) uuid: String,
}

/// What the HUD needs to know of where Play is seen from.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct View {
    pub(crate) mode: CameraMode,
    /// Where the player's aim lands, when that is not mid-view.
    pub(crate) aim: Option<[f32; 3]>,
    /// The player's eye.
    pub(crate) player: [f64; 3],
}

impl View {
    /// The view of the player at `place`.
    pub(crate) fn of(s: &fio_sim::session::PlaySession, place: usize) -> View {
        View {
            mode: s.players[place].camera.mode(),
            aim: s.view_of(place).aim.map(|p| p.map(|v| v as f32)),
            player: s.render_eye_of(place).pos,
        }
    }
}

impl View {
    /// The crosshair's place in a view of `w` by `h` seen by `camera`.
    fn crosshair(&self, camera: &crate::gfx::Camera, w: f32, h: f32) -> Option<(f32, f32)> {
        let Some(p) = self.aim else {
            return (self.mode == CameraMode::FirstPerson).then_some((w / 2.0, h / 2.0));
        };
        let (f, s, u) = camera.basis();
        let v = [0, 1, 2].map(|k| p[k] - camera.pos[k]);
        let along = |a: [f32; 3]| v[0] * a[0] + v[1] * a[1] + v[2] * a[2];
        let depth = along(f);
        let half = h / 2.0 / (camera.fov_y.to_radians() / 2.0).tan();
        (depth > 0.1).then(|| {
            (
                w / 2.0 + along(s) / depth * half,
                h / 2.0 - along(u) / depth * half,
            )
        })
    }
}

/// Play's HUD state between frames.
pub(crate) struct PlayHud {
    pub(crate) look: Look,
    /// The second half of a split screen: laid out from the right.
    from_right: bool,
    /// A package has the window to itself: there is no editor to go back to.
    pub(crate) packaged: bool,
    /// As of the last hand-off.
    pub(crate) state: fio_sim::hud::Hud,
    items: [Option<ItemLook>; 5],
    /// A flyer with its own mouth ready to shoot: it aims with no weapon.
    mouth: bool,
    clock: Instant,
    health: HealthFade,
    cinematic: CinematicFade,
    switch_seen: u64,
    switch_at: Option<f64>,
    shots_seen: u64,
    flash_frames: u32,
    hits_seen: u64,
    /// Damage marks: where, and when the HUD first saw them.
    marks: Vec<([f64; 3], f64)>,
    timer: TimerFade,
    pub(crate) smoking: crate::smoking::Smoking,
    pictures: Pictures,
    pub(crate) messages: Messages,
    pub(crate) cards: crate::achievements::Cards,
    pub(crate) images: crate::cutscene_images_ui::CutsceneImages,
    /// Name and UUID selected by the Play console's `pick` command.
    pick_label: Option<ConsolePickLabel>,
    /// Nothing comes from the host of the match just now.
    pub(crate) stuck: bool,
    /// Frames shown in the last second (`PresentStats::fps`).
    pub(crate) fps: Option<f64>,
    /// `_level_complete_btn_rect`, for the click.
    pub(crate) level_button: Option<Rect>,
    /// The Play view's middle (where the taken mouse is).
    pub(crate) view_centre: Option<Pos2>,
}

impl Default for PlayHud {
    fn default() -> Self {
        PlayHud {
            look: Look::default(),
            from_right: false,
            packaged: false,
            state: Default::default(),
            items: Default::default(),
            mouth: false,
            clock: Instant::now(),
            health: HealthFade::default(),
            cinematic: CinematicFade::default(),
            switch_seen: 0,
            switch_at: None,
            shots_seen: 0,
            flash_frames: 0,
            hits_seen: 0,
            marks: Vec::new(),
            timer: TimerFade::default(),
            smoking: Default::default(),
            pictures: Pictures::default(),
            messages: Messages::default(),
            cards: Default::default(),
            images: Default::default(),
            pick_label: None,
            stuck: false,
            fps: None,
            level_button: None,
            view_centre: None,
        }
    }
}

/// The FPS counter's place in the view `rect`.
pub(crate) fn fps_box(rect: Rect) -> Rect {
    let x = rect.left() + rect.width().floor() - 100.0 - 5.0;
    Rect::from_min_size(pos2(x, rect.top() + 5.0), vec2(100.0, 20.0))
}

impl PlayHud {
    /// They were another renderer's.
    pub(crate) fn forget_pictures(&mut self) {
        self.pictures.scaled.clear();
    }

    /// Seconds on the HUD's clock (`time.perf_counter()`).
    pub(crate) fn now(&self) -> f64 {
        self.clock.elapsed().as_secs_f64()
    }

    /// Play started: settings from `ini`, the session's items.
    pub(crate) fn start(&mut self, ini: &str, s: &fio_sim::session::PlaySession) {
        let pictures = std::mem::take(&mut self.pictures);
        *self = PlayHud {
            pictures,
            ..Default::default()
        };
        self.look = Look::from_ini(ini);
        self.health.enabled = self.look.fade;
        if !self.look.fade {
            self.health.alpha = 1.0;
            self.health.from = 1.0;
        }
        for slot in 0..5 {
            self.items[slot] = s.players.arms.items.by_slot(slot).map(|it| ItemLook {
                hud_sprite: it.hud_sprite.clone(),
                hud_align: it.hud_align.clone(),
                hud_height: it.hud_height,
                world_sprite: it.world_sprite.clone(),
                weapon: it.weapon.as_ref().map(|w| (w.fires(), w.ammo_per_shot)),
                muzzle_flash: it
                    .weapon
                    .as_ref()
                    .map(|w| w.muzzle_flash.clone())
                    .unwrap_or_default(),
            });
        }
    }

    /// The lines beside the health: the shots for what is ready to shoot and
    /// the armour. (A flyer's mouth is a weapon as any that is never used up,
    /// whoever plays the flyer or watches it.)
    pub(crate) fn counts(&self) -> Vec<String> {
        let own = self.mouth.then_some((true, 0));
        let held = self.item(self.state.active).and_then(|i| i.weapon);
        stat_lines(
            self.look.style,
            own.or(held),
            self.state.ammo,
            self.state.armor,
        )
    }

    /// Whether the weapon taken up is seen: a flyer's too, though it has no
    /// hands (owner), but none while it shoots with its mouth.
    pub(crate) fn shows_weapon(&self) -> bool {
        self.state.active.is_some() && !self.mouth
    }

    /// Whether there is anything to aim with.
    pub(crate) fn aims(&self) -> bool {
        self.mouth || self.state.active.is_some()
    }

    /// Play stopped.
    pub(crate) fn clear(&mut self) {
        let pictures = std::mem::take(&mut self.pictures);
        let look = self.look.clone();
        *self = PlayHud {
            pictures,
            look,
            ..Default::default()
        };
    }

    /// The hand-off's read (`_draw_frame`'s `_cached_*`): the slot-key
    /// flash starts on a new switch, the muzzle flash on a new shot, a
    /// damage mark is dated when first seen.
    pub(crate) fn read(&mut self, world: &fio_world::World, s: &fio_sim::session::PlaySession) {
        self.read_of(world, s, s.seat());
    }

    /// [`Self::read`] for the player at `place`.
    pub(crate) fn read_of(
        &mut self,
        world: &fio_world::World,
        s: &fio_sim::session::PlaySession,
        place: usize,
    ) {
        if !self.state.read_of(world, s, place) {
            return;
        }
        let player = s.players.get(place);
        self.mouth = player.is_some_and(|p| p.arms.uses_mouth());
        let now = self.now();
        if self.state.switch_serial != self.switch_seen {
            self.switch_seen = self.state.switch_serial;
            self.switch_at = Some(now);
        }
        if self.state.shots > self.shots_seen {
            self.flash_frames = MUZZLE_FLASH_FRAMES;
        }
        self.shots_seen = self.state.shots;
        for &(at, hit) in &self.state.marks {
            if hit > self.hits_seen {
                self.marks.push((at, now));
            }
        }
        if let Some(&(_, hit)) = self.state.marks.last() {
            self.hits_seen = self.hits_seen.max(hit);
        }
    }

    /// What the one watched has, instead of the player's own.
    pub(crate) fn show_watched(&mut self, has: crate::watching::Has) {
        let s = &mut self.state;
        // (Fired: fewer shots for the same weapon.)
        if s.active == has.slot && has.slot.is_some() && has.ammo < s.ammo {
            self.flash_frames = MUZZLE_FLASH_FRAMES;
        }
        (s.health, s.armor, s.ammo) = (has.health, 0.0, has.ammo);
        (s.active, s.shown, s.offset) = (has.slot, has.slot, 0.0);
        (s.dead, s.death) = (false, None);
        s.keys = has.keys;
        s.keys.sort();
        self.mouth = has.flies && has.slot.is_none();
    }

    /// Whether something on the HUD is moving (a fade, a flash, a mark).
    pub(crate) fn animating(&self) -> bool {
        self.switch_at.is_some()
            || self.flash_frames > 0
            || !self.marks.is_empty()
            || self.messages.busy()
            || self.cards.busy()
            || self.state.timer.is_some()
            || self.look.show_fps
            || self.item(self.state.active).is_some_and(ItemLook::smokes)
    }

    /// `set_hud_style(style, font)`: false when refused.
    pub(crate) fn set_style(&mut self, style: u8, font: Option<&str>) -> bool {
        if style > 4 {
            return false;
        }
        let mut over = None;
        if let (4, Some(name)) = (style, font) {
            match resolve_font(name) {
                Some(f) => over = Some(f),
                None => return false,
            }
        }
        self.look.style = style;
        self.look.font = over;
        self.look.runtime_visible = Some(style != 0);
        true
    }

    /// `set_hud_fade_enabled`.
    pub(crate) fn set_fade(&mut self, on: bool) {
        self.look.fade = on;
        self.health.set_enabled(on, self.state.health);
    }

    /// Set or clear the console pick label.
    pub(crate) fn set_console_pick_label(&mut self, label: Option<ConsolePickLabel>) {
        self.pick_label = label;
    }

    fn item(&self, slot: Option<usize>) -> Option<&ItemLook> {
        self.items.get(slot?)?.as_ref()
    }

    /// The overlays over the Play view `rect`, in `qt_game_view`'s order:
    /// FPS, the HUD (with the key prompts of `key_hud`), damage
    /// indicators, the death screen, the level-complete screen, a cutscene's
    /// images, messages, achievements. What is Player 1's own goes in `one` (split screen:
    /// the left half).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &mut self,
        painter: &Painter,
        rect: Rect,
        one: Rect,
        root: &std::path::Path,
        camera: &crate::gfx::Camera,
        view: View,
        key_hud: &mut crate::key_hud::KeyHud,
    ) {
        let now = self.now();
        self.view_centre = Some(rect.center());
        if self.look.show_fps {
            self.draw_fps(painter, rect);
        }
        self.draw_own(painter, one, root, camera, view, key_hud);
        if self.stuck {
            draw_stuck(painter, rect);
        }
        if let Some(label) = &self.pick_label {
            self.draw_console_pick_label(painter, rect, label);
        }
        self.level_button = None;
        if let Some(ui) = self.state.level_complete.clone() {
            self.level_button = Some(draw_level_complete(painter, rect, ui.title, ui.button_text));
        }
        self.images.draw(painter, rect);
        self.messages.draw(painter, rect, now);
        self.cards.draw(painter, rect, now);
    }

    /// What is one player's own, over their view `one`: the HUD, the damage
    /// indicators, the death screen.
    fn draw_own(
        &mut self,
        painter: &Painter,
        one: Rect,
        root: &std::path::Path,
        camera: &crate::gfx::Camera,
        view: View,
        key_hud: &mut crate::key_hud::KeyHud,
    ) {
        let now = self.now();
        let hud_alpha = self.cinematic.update(self.state.cinematic, now);
        let health_alpha = self.health.update(self.state.health, now);
        if self.look.visible() {
            let cross = view.crosshair(camera, one.width().floor(), one.height().floor());
            self.draw_hud(
                &painter.with_clip_rect(one),
                one,
                root,
                now,
                hud_alpha,
                health_alpha,
                (view.mode, cross),
                key_hud,
            );
        }
        self.marks.retain(|m| now - m.1 < DAMAGE_MARK_TIME);
        if !self.marks.is_empty()
            && !self.state.dead
            && self.look.damage_indicators
            && !self.state.cinematic
        {
            self.draw_damage(&painter.with_clip_rect(one), one, camera, view.player, now);
        }
        if let Some(words) = &self.state.death {
            draw_death_screen(painter, one, words, self.packaged);
        }
        if self.flash_frames > 0 {
            self.flash_frames -= 1;
        }
    }

    /// A HUD for one more player, as this one is set up.
    pub(crate) fn another(&self) -> PlayHud {
        let mut hud = PlayHud {
            look: self.look.clone(),
            items: self.items.clone(),
            from_right: true,
            ..Default::default()
        };
        hud.health.enabled = hud.look.fade;
        if !hud.look.fade {
            hud.health.alpha = 1.0;
            hud.health.from = 1.0;
        }
        hud
    }

    /// Split screen (`_draw_hud_splitscreen`; the owner: each half is
    /// whole): `second`'s HUD in `half`, the line between the halves and who
    /// is who. This one drew the first player's into `one`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_second(
        &mut self,
        second: &mut PlayHud,
        painter: &Painter,
        one: Rect,
        half: Rect,
        root: &std::path::Path,
        camera: &crate::gfx::Camera,
        view: View,
        key_huds: [&mut crate::key_hud::KeyHud; 2],
    ) {
        if second.look != self.look {
            let fade = second.look.fade;
            second.look = self.look.clone();
            if second.look.fade != fade {
                second.set_fade(self.look.fade);
            }
        }
        second.packaged = self.packaged;
        // (One set of pictures for both.)
        let [first_keys, keys] = key_huds;
        std::mem::swap(&mut second.pictures, &mut self.pictures);
        keys.swap_images(first_keys);
        second.draw_own(
            &painter.with_clip_rect(half),
            half,
            root,
            camera,
            view,
            keys,
        );
        keys.swap_images(first_keys);
        std::mem::swap(&mut second.pictures, &mut self.pictures);
        let line = |width: f32, colour| {
            painter.vline(
                half.left(),
                half.y_range(),
                egui::Stroke::new(width, colour),
            );
        };
        line(4.0, Color32::BLACK);
        line(2.0, Color32::from_gray(80));
        if !self.look.visible() || self.state.cinematic {
            return;
        }
        let label = Font::pt(Face::UiBold, 11.0);
        for (r, name, colour) in [
            (one, "P1", Color32::from_rgb(255, 200, 50)),
            (half, "P2", Color32::from_rgb(0, 200, 255)),
        ] {
            hud_text::text_at(painter, r.left() + 8.0, r.top() + 22.0, name, label, colour);
        }
    }

    /// Python's `_draw_console_pick_label`: object name and UUID at the
    /// top of the frozen Play view.
    fn draw_console_pick_label(&self, painter: &Painter, rect: Rect, label: &ConsolePickLabel) {
        let title = Font::pt(Face::UiBold, 22.0);
        let detail = Font::pt(Face::Ui, 12.0);
        let uuid = format!(
            "UUID {}",
            if label.uuid.is_empty() {
                "(none)"
            } else {
                &label.uuid
            }
        );
        let title_w = hud_text::advance(painter, title, &label.name);
        let detail_w = hud_text::advance(painter, detail, &uuid);
        let width = (title_w.max(detail_w) + 28.0).min((rect.width() - 16.0).max(80.0));
        let panel = Rect::from_min_size(
            pos2(rect.center().x - width * 0.5, rect.top() + 12.0),
            vec2(width, 58.0),
        );
        painter.rect_filled(panel, 0.0, Color32::from_black_alpha(190));
        let title_x = panel.center().x - title_w.min(width - 16.0) * 0.5;
        let detail_x = panel.center().x - detail_w.min(width - 16.0) * 0.5;
        hud_text::shadowed(
            painter,
            pos2(title_x, panel.top() + 27.0),
            2.0,
            &label.name,
            title,
            Color32::BLACK,
            Color32::WHITE,
        );
        hud_text::shadowed(
            painter,
            pos2(detail_x, panel.top() + 46.0),
            1.0,
            &uuid,
            detail,
            Color32::BLACK,
            GREY,
        );
    }

    /// The FPS counter over the 3D view in Edit (Python draws it in
    /// every mode while `[Display] show_fps` is on).
    pub(crate) fn edit_fps(&self, painter: &Painter, rect: Rect) {
        if self.look.show_fps {
            self.draw_fps(painter, rect);
        }
    }

    /// `_draw_fps_counter`.
    fn draw_fps(&self, painter: &Painter, rect: Rect) {
        let at = fps_box(rect);
        let x = at.left();
        painter.rect_filled(at, 0.0, Color32::from_black_alpha(128));
        hud_text::text_at(
            painter,
            x + 5.0,
            rect.top() + 20.0,
            &self.fps.map_or("FPS: -".into(), |n| format!("FPS: {n:.0}")),
            Font::pt(Face::Ui, 10.0),
            Color32::WHITE,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_hud(
        &mut self,
        base: &Painter,
        rect: Rect,
        root: &std::path::Path,
        now: f64,
        hud_alpha: f64,
        health_alpha: f64,
        (mode, cross): (CameraMode, Option<(f32, f32)>),
        key_hud: &mut crate::key_hud::KeyHud,
    ) {
        if self.state.cinematic {
            return;
        }
        let ctx = base.ctx().clone();
        let (w, h) = (rect.width().floor(), rect.height().floor());
        let (wi, hi) = (w as i32, h as i32);
        let o = rect.min;
        let style = self.look.style;
        let opacity = if style == 3 {
            1.0
        } else {
            self.look.opacity / 100.0
        };
        let health_alpha = if style == 3 {
            1.0
        } else {
            health_alpha.clamp(0.0, 1.0)
        };
        let mut painter = base.clone();
        painter.multiply_opacity((hud_alpha.clamp(0.0, 1.0) * opacity) as f32);
        let active = self.state.active;
        let held = self.item(active).cloned();
        let (shown_slot, drop) = (self.state.shown, self.state.offset);
        let shown = if shown_slot == active {
            held.clone()
        } else {
            self.item(shown_slot).cloned()
        };

        let face = self.look.status_face();
        let health_font = Font::pt(face, health_point_size(style, hi) as f32);
        // Style 3's is the health font at 24 points: the same face.
        let ammo_font = Font::pt(face, ammo_point_size(style, hi) as f32);

        // The weapon, under the counts; beside them where they are on its
        // side (room for three digits each, so it does not move with them).
        let clear = if self.from_right {
            hud_text::advance(&painter, health_font, "000")
                + hud_text::advance(&painter, ammo_font, "000")
        } else {
            0.0
        };
        if let (Some(_), Some(_), Some(item)) = (active, shown_slot, shown.as_ref()) {
            if drop < 1.0 && mode == CameraMode::FirstPerson && self.shows_weapon() {
                if let Some([pw, ph]) = self.pictures.size(root, &item.hud_sprite) {
                    let target_h = (item.hud_height * h as f64 / 600.0) as i64;
                    let target_w = if ph > 0 {
                        (pw as f64 * (target_h as f64 / ph as f64)) as i64
                    } else {
                        target_h
                    };
                    let (sw, sh) = keep_aspect(pw as i64, ph as i64, target_w, target_h);
                    if sw > 0 && sh > 0 {
                        if let Some(tex) =
                            self.pictures
                                .at(&ctx, root, &item.hud_sprite, sw as usize, sh as usize)
                        {
                            let x = match item.hud_align.as_str() {
                                "center" => ((w as i64 - sw).div_euclid(2)) as f32,
                                "left" => 20.0,
                                _ => ((w - clear) as i64 - sw - 20).max(0) as f32,
                            };
                            let y = (h as i64 - sh) as f32 + (drop * sh as f64).round() as f32;
                            let size = vec2(sw as f32, sh as f32);
                            let smokes = item.smokes();
                            if smokes {
                                let pictures = &mut self.pictures;
                                self.smoking.draw(
                                    &painter,
                                    rect,
                                    now,
                                    (&tex, Rect::from_min_size(o + vec2(x, y), size)),
                                    |path, smaller, light| {
                                        pictures.soft(&ctx, root, path, smaller, light)
                                    },
                                );
                            } else {
                                draw_texture(&painter, &tex, o + vec2(x, y), size);
                                self.smoking.rest();
                            }
                            if self.flash_frames > 0 && !item.muzzle_flash.is_empty() {
                                if let Some(flash) = self.pictures.at(
                                    &ctx,
                                    root,
                                    &item.muzzle_flash,
                                    sw as usize,
                                    sh as usize,
                                ) {
                                    draw_texture(&painter, &flash, o + vec2(x, y), size);
                                }
                            }
                        }
                    }
                }
            }
        }

        // Health, bottom left (bottom right for the second of two); ammo and
        // armour beside it.
        let health_text = (self.state.health as i64).to_string();
        // `_hud_count_baseline`: a margin in proportion to the view.
        let margin = ((hi as f64 * 0.012) as i32).max(4) as f32;
        let ink = hud_text::ink_bottom(&painter, health_font, &health_text);
        let health_y = h - margin - ink.max(0.0);
        let health_w = hud_text::advance(&painter, health_font, &health_text);
        let health_x = if self.from_right {
            w - health_w - 2.0
        } else {
            0.0
        };
        {
            let mut p = painter.clone();
            p.multiply_opacity(health_alpha as f32);
            hud_text::shadowed(
                &p,
                o + vec2(health_x, health_y),
                2.0,
                &health_text,
                health_font,
                COUNT_SHADOW,
                ORANGE,
            );
        }
        let lines = self.counts();
        if !lines.is_empty() {
            let gap = if style == 3 {
                2.0 * hud_text::advance(&painter, health_font, " ")
            } else {
                0.0
            };
            let line_h = ammo_font.metrics().ascent;
            let mut baseline = health_y - line_h * (lines.len() - 1) as f32;
            let colour = if style == 3 {
                Color32::WHITE
            } else {
                AMMO_GREEN
            };
            for text in &lines {
                let ammo_x = if self.from_right {
                    health_x - gap - hud_text::advance(&painter, ammo_font, text)
                } else {
                    health_x + health_w + gap
                };
                hud_text::shadowed(
                    &painter,
                    o + vec2(ammo_x, baseline),
                    2.0,
                    text,
                    ammo_font,
                    COUNT_SHADOW,
                    colour,
                );
                baseline += line_h;
            }
        }

        // The crosshair (a 4 px black cross under a 2 px green one, square
        // caps, as QPen draws them).
        // (None behind a cigarette held up.)
        if let (true, Some((cx, cy))) = (self.aims() && self.smoking.aims() > 0.5, cross) {
            let (cx, cy) = (cx.floor(), cy.floor());
            for (half, len, colour) in [
                (2.0, 12.0, Color32::BLACK),
                (1.0, 11.0, Color32::from_rgb(0, 255, 0)),
            ] {
                painter.rect_filled(
                    Rect::from_min_max(
                        o + vec2(cx - len, cy - half),
                        o + vec2(cx + len, cy + half),
                    ),
                    0.0,
                    colour,
                );
                painter.rect_filled(
                    Rect::from_min_max(
                        o + vec2(cx - half, cy - len),
                        o + vec2(cx + half, cy + len),
                    ),
                    0.0,
                    colour,
                );
            }
        }

        // The shown timer, then the key prompts, messages and hint.
        let timer = self.timer.shown(self.state.timer.as_ref(), now);
        if let Some((elapsed, last_fire, line, alpha)) = timer {
            draw_screen_timer(&painter, o, elapsed, last_fire, &line, alpha);
        }
        key_hud.draw(&painter, rect, root);

        // The corner: the item's flash and the keys.
        let mut item_alpha = 0.0;
        if held.is_some() {
            if mode == CameraMode::Overhead {
                item_alpha = 1.0;
            } else if let Some(at) = self.switch_at {
                item_alpha = weapon_switch_alpha(now - at);
                if item_alpha <= 0.0 {
                    self.switch_at = None;
                }
            }
        }
        let item_size = match (&held, item_alpha > 0.0) {
            (Some(it), true) => self.pictures.size(root, &it.world_sprite),
            _ => None,
        };
        let (item_rect, key_rects) = corner_layout(
            wi,
            hi,
            HUD_MARGIN as i32,
            item_size.is_some(),
            self.state.keys.len(),
        );
        // In the corner the counts leave free.
        let other_side = |r: [i32; 4]| {
            if self.from_right {
                [wi - r[0] - r[2], r[1], r[2], r[3]]
            } else {
                r
            }
        };
        let item_rect = item_rect.map(other_side);
        let key_rects: Vec<[i32; 4]> = key_rects.into_iter().map(other_side).collect();
        if let (Some(r), Some([pw, ph]), Some(it)) = (item_rect, item_size, held.as_ref()) {
            let (sw, sh) = keep_aspect(pw as i64, ph as i64, r[2] as i64, r[2] as i64);
            if let Some(tex) =
                self.pictures
                    .at(&ctx, root, &it.world_sprite, sw as usize, sh as usize)
            {
                let mut p = painter.clone();
                p.multiply_opacity(item_alpha as f32);
                let min = vec2(
                    (r[0] + (r[2] - sw as i32) / 2) as f32,
                    (r[1] + (r[2] - sh as i32) / 2) as f32,
                );
                draw_texture(&p, &tex, o + min, vec2(sw as f32, sh as f32));
            }
        }
        let keys = self.state.keys.clone();
        for (name, r) in keys.iter().zip(key_rects) {
            // (A game's own "key" may be called by its picture.)
            let path = match name.starts_with("assets/") {
                true => &**name,
                false => fio_entities::prop::key_sprite_path(name),
            };
            let at = o + vec2(r[0] as f32, r[1] as f32);
            match self.pictures.size(root, path) {
                Some([pw, ph]) => {
                    let (sw, sh) =
                        keep_aspect(pw as i64, ph as i64, CORNER_ICON as i64, CORNER_ICON as i64);
                    if let Some(tex) = self.pictures.at(&ctx, root, path, sw as usize, sh as usize)
                    {
                        draw_texture(&painter, &tex, at, vec2(sw as f32, sh as f32));
                    }
                }
                None => draw_key_fallback(&painter, name, at, CORNER_ICON as f32),
            }
        }
    }

    /// `_draw_damage_indicators`: an arc at the edge of the view on the
    /// side each recent hit came from, an arrow head pointing out at it.
    fn draw_damage(
        &self,
        painter: &Painter,
        rect: Rect,
        camera: &crate::gfx::Camera,
        player: [f64; 3],
        now: f64,
    ) {
        let (f, s, u) = camera.basis();
        let d = |v: [f32; 3]| v.map(|c| c as f64);
        let (w, h) = (rect.width() as f64, rect.height() as f64);
        let side = w.min(h);
        let radius = side * ARC_RADIUS;
        let band = side * ARC_WIDTH;
        let (outer, inner) = (radius + band / 2.0, radius - band / 2.0);
        let start = 90.0 - ARC_SPAN / 2.0;
        let drop = outer + band * 1.15;
        let margin = (band * 0.25).max(3.0);
        let centre = rect.center();
        const STEPS: usize = 24;
        for &(at, seen) in &self.marks {
            let Some(bearing) = damage_bearing(d(s), d(u), d(f), player, at) else {
                continue;
            };
            let strength = 1.0 - (now - seen) / DAMAGE_MARK_TIME;
            let alpha = ARC_OPACITY * (strength * 2.0).clamp(0.0, 1.0);
            let (ex, ey) = damage_edge_point(bearing, w, h, margin);
            let (sb, cb) = bearing.sin_cos();
            // Local (y down) -> screen: turned clockwise by the bearing,
            // then to the edge point.
            let place = |x: f64, y: f64| {
                pos2(
                    centre.x + (ex + x * cb - y * sb) as f32,
                    centre.y + (ey + x * sb + y * cb) as f32,
                )
            };
            let colour = |a: f64| {
                Color32::from_rgba_unmultiplied(
                    ARC_COLOUR[0],
                    ARC_COLOUR[1],
                    ARC_COLOUR[2],
                    (255.0 * a).clamp(0.0, 255.0) as u8,
                )
            };
            let mut mesh = Mesh::default();
            for i in 0..=STEPS {
                let t = i as f64 / STEPS as f64;
                let deg = start + ARC_SPAN * t;
                let (sa, ca) = deg.to_radians().sin_cos();
                // Strongest in the middle of the arc, gone at its ends.
                let a = alpha * (1.0 - (2.0 * t - 1.0).abs());
                let c = colour(a);
                mesh.colored_vertex(place(outer * ca, drop - outer * sa), c);
                mesh.colored_vertex(place(inner * ca, drop - inner * sa), c);
                if i > 0 {
                    let k = (2 * i) as u32;
                    mesh.add_triangle(k - 2, k - 1, k);
                    mesh.add_triangle(k - 1, k + 1, k);
                }
            }
            painter.add(Shape::mesh(mesh));
            let solid = colour(alpha);
            let head = [
                place(0.0, 0.0),
                place(band * 0.95, band * 0.95),
                place(-band * 0.95, band * 0.95),
            ];
            painter.add(Shape::convex_polygon(head.to_vec(), solid, Stroke::NONE));
        }
    }
}

/// `_draw_screen_timer`: the clock top left, swelling about its left
/// edge's middle when the timer fires, its line after it.
fn draw_screen_timer(
    painter: &Painter,
    o: Pos2,
    elapsed: f64,
    last_fire: f64,
    line: &str,
    alpha: f64,
) {
    if alpha <= 0.0 {
        return;
    }
    let (text, scale) = screen_timer_look(elapsed, last_fire);
    let scale = scale as f32;
    let font = Font::pt(Face::UiBold, 14.0);
    let m = font.metrics();
    let x = HUD_MARGIN;
    let mid = HUD_MARGIN + m.height() / 2.0;
    let baseline = (m.ascent - m.descent) / 2.0;
    let mut p = painter.clone();
    p.multiply_opacity(alpha as f32);
    let big = font.scaled(scale);
    hud_text::text_at(
        &p,
        o.x + x + 2.0 * scale,
        o.y + mid + (baseline + 2.0) * scale,
        &text,
        big,
        Color32::BLACK,
    );
    hud_text::text_at(&p, o.x + x, o.y + mid + baseline * scale, &text, big, GREY);
    if !line.is_empty() {
        let small = Font {
            face: Face::UiBold,
            px: (font.px * 0.75).max(7.0 * 96.0 / 72.0),
        };
        let mut q = painter.clone();
        q.multiply_opacity((alpha * 0.75) as f32);
        let sx = x
            + (hud_text::advance(painter, font, &text) + 2.0) * scale
            + hud_text::advance(painter, font, "  ");
        let sy = mid + baseline;
        hud_text::shadowed(&q, o + vec2(sx, sy), 1.0, line, small, Color32::BLACK, GREY);
    }
}

/// `_draw_key_fallback`: a key drawn in its colour.
fn draw_key_fallback(painter: &Painter, name: &str, at: Pos2, size: f32) {
    let (fill, edge) = match name {
        "blue_key" => ([50, 100, 200], [40, 80, 160]),
        "red_key" => ([200, 50, 50], [160, 40, 40]),
        "yellow_key" => ([200, 200, 50], [160, 160, 40]),
        "green_key" => ([50, 200, 50], [40, 160, 40]),
        _ => ([150, 150, 150], [120, 120, 120]),
    };
    let rgb = |c: [u8; 3]| Color32::from_rgb(c[0], c[1], c[2]);
    let r = Rect::from_min_size(at, vec2(size, size));
    painter.rect(
        r,
        4.0,
        rgb(fill),
        Stroke::new(2.0, rgb(edge)),
        egui::StrokeKind::Middle,
    );
    let white = Stroke::new(2.0, Color32::WHITE);
    let mid = at.y + (size / 2.0).floor();
    painter.line_segment([pos2(at.x + 8.0, mid), pos2(at.x + size - 8.0, mid)], white);
    painter.circle_stroke(pos2(at.x + 10.0, mid), 6.0, white);
    painter.line_segment(
        [
            pos2(at.x + size - 10.0, mid),
            pos2(at.x + size - 10.0, mid + 6.0),
        ],
        white,
    );
    painter.line_segment(
        [
            pos2(at.x + size - 14.0, mid),
            pos2(at.x + size - 14.0, mid + 4.0),
        ],
        white,
    );
}

/// What Escape does on the death screen (`App::pause_key`): it ends Play.
pub(crate) fn death_line(packaged: bool) -> &'static str {
    if packaged {
        "Press Escape to leave the game"
    } else {
        "Press Escape to return to the editor"
    }
}

/// `_draw_death_screen`, in the map's words where it has its own.
pub(crate) fn draw_death_screen(
    painter: &Painter,
    rect: Rect,
    words: &fio_sim::hud::DeathScreen,
    packaged: bool,
) {
    let or = |own: &'_ str, fio: &'static str| {
        if own.is_empty() {
            fio.to_string()
        } else {
            own.to_string()
        }
    };
    let (said, text) = (
        or(&words.title, "DIED"),
        or(&words.line, death_line(packaged)),
    );
    let (said, text) = (said.as_str(), text.as_str());
    let (w, h) = (rect.width().floor(), rect.height().floor());
    painter.rect_filled(rect, 0.0, Color32::from_rgba_unmultiplied(120, 0, 0, 160));
    // As large as the view takes, 64 points at most.
    let fits = w * 0.9 / hud_text::advance(painter, Font::pt(Face::UiBold, 64.0), said);
    let title = Font::pt(Face::UiBold, (64.0 * fits).clamp(8.0, 64.0));
    let tx = ((w - hud_text::advance(painter, title, said)) / 2.0).floor();
    let ty = (h / 2.0).floor() - 20.0;
    let o = rect.min;
    hud_text::text_at(
        painter,
        o.x + tx + 3.0,
        o.y + ty + 3.0,
        said,
        title,
        Color32::from_rgba_unmultiplied(60, 0, 0, 220),
    );
    hud_text::text_at(
        painter,
        o.x + tx,
        o.y + ty,
        said,
        title,
        Color32::from_rgb(255, 60, 60),
    );
    let fits = w * 0.9 / hud_text::advance(painter, Font::pt(Face::Ui, 18.0), text);
    let sub = Font::pt(Face::Ui, (18.0 * fits).clamp(8.0, 18.0));
    let sx = ((w - hud_text::advance(painter, sub, text)) / 2.0).floor();
    let sy = ty + 60.0;
    hud_text::text_at(
        painter,
        o.x + sx + 2.0,
        o.y + sy + 2.0,
        text,
        sub,
        Color32::from_rgba_unmultiplied(0, 0, 0, 180),
    );
    hud_text::text_at(
        painter,
        o.x + sx,
        o.y + sy,
        text,
        sub,
        Color32::from_rgb(220, 180, 180),
    );
}

/// `_draw_level_complete_overlay`: the dimmed view, the title, the button
/// (its rect returned, for the click) and the keys' hint.
pub(crate) fn draw_level_complete(
    painter: &Painter,
    rect: Rect,
    title: &str,
    button: &str,
) -> Rect {
    let (w, h) = (rect.width().floor(), rect.height().floor());
    let o = rect.min;
    painter.rect_filled(rect, 0.0, Color32::from_black_alpha(180));
    let tf = Font::pt(Face::UiBold, 48.0);
    let tx = ((w - hud_text::advance(painter, tf, title)) / 2.0).floor();
    hud_text::text_at(
        painter,
        o.x + tx,
        o.y + (h / 2.0).floor() - 60.0,
        title,
        tf,
        Color32::from_rgb(255, 215, 0),
    );
    let (bw, bh) = (280.0, 50.0);
    let bx = ((w - bw) / 2.0).floor();
    let by = (h / 2.0).floor();
    let b = Rect::from_min_size(o + vec2(bx, by), vec2(bw, bh));
    painter.rect(
        b,
        0.0,
        Color32::from_rgba_unmultiplied(60, 60, 60, 220),
        Stroke::new(2.0, Color32::from_gray(200)),
        egui::StrokeKind::Middle,
    );
    let bf = Font::pt(Face::UiBold, 16.0);
    let btx = bx + ((bw - hud_text::advance(painter, bf, button)) / 2.0).floor();
    hud_text::text_at(
        painter,
        o.x + btx,
        o.y + by + 34.0,
        button,
        bf,
        Color32::WHITE,
    );
    let hf = Font::pt(Face::Ui, 12.0);
    let hint = "E to continue, Esc to cancel";
    let hx = ((w - hud_text::advance(painter, hf, hint)) / 2.0).floor();
    hud_text::text_at(
        painter,
        o.x + hx,
        o.y + by + bh + 30.0,
        hint,
        hf,
        Color32::from_gray(180),
    );
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    // Every expected number below is what Python's own function returns
    // (`engine/view_hud.py`, `engine/logic_render.py`), printed by
    // a script calling them.

    #[test]
    fn health_sizes_are_pythons() {
        for (style, h, pt) in [
            (1, 300, 42),
            (1, 600, 51),
            (1, 720, 61),
            (1, 800, 68),
            (1, 1200, 68),
            (2, 300, 32),
            (2, 600, 39),
            (2, 720, 46),
            (2, 800, 52),
            (2, 1000, 52),
            (3, 720, 24),
            (4, 600, 51),
            (4, 720, 61),
        ] {
            assert_eq!(health_point_size(style, h), pt, "style {style} h {h}");
        }
        assert_eq!(ammo_point_size(1, 720), 32);
        assert_eq!(ammo_point_size(1, 300), 22);
        assert_eq!(ammo_point_size(1, 1200), 36);
        assert_eq!(ammo_point_size(3, 720), 24);
    }

    #[test]
    fn stat_lines_are_pythons() {
        let inf = "\u{221e}";
        assert_eq!(stat_lines(1, Some((true, 1)), 25, 0.0), ["25"]);
        assert_eq!(stat_lines(1, Some((true, 1)), -3, 40.0), ["0", "40"]);
        assert_eq!(stat_lines(1, Some((true, 1)), 7, 12.7), ["7", "12"]);
        assert_eq!(stat_lines(1, Some((true, 0)), -3, 40.0), [inf, "40"]);
        assert!(stat_lines(1, Some((false, 0)), 25, 0.0).is_empty());
        assert_eq!(stat_lines(1, None, 7, 12.7), ["12"]);
        assert_eq!(stat_lines(2, Some((true, 1)), -3, 40.0), ["0  40"]);
        assert_eq!(
            stat_lines(3, Some((true, 0)), 7, 12.7),
            [format!("{inf}  12")]
        );
        assert_eq!(stat_lines(2, None, 25, 0.0), Vec::<String>::new());
    }

    #[test]
    fn switch_flash_is_pythons() {
        for (t, a) in [
            (-0.1, 0.0),
            (0.0, 0.0),
            (0.04, 0.5),
            (0.08, 1.0),
            (0.2, 1.0),
            (0.43, 1.0),
            (0.5, 0.5333333333333332),
            (0.6, 0.0),
        ] {
            assert!(
                (weapon_switch_alpha(t) - a).abs() < 1e-12,
                "{t}: {}",
                weapon_switch_alpha(t)
            );
        }
        assert!(weapon_switch_alpha(0.58) < 1e-12);
    }

    #[test]
    fn corner_layout_is_pythons() {
        assert_eq!(corner_layout(1280, 720, 20, false, 0), (None, vec![]));
        assert_eq!(
            corner_layout(1280, 720, 20, false, 3).1,
            vec![
                [1160, 600, 100, 100],
                [1120, 600, 100, 100],
                [1080, 600, 100, 100]
            ]
        );
        let (item, keys) = corner_layout(1280, 720, 20, true, 3);
        assert_eq!(item, Some([1160, 600, 100, 100]));
        assert_eq!(
            keys,
            vec![
                [1045, 600, 100, 100],
                [1005, 600, 100, 100],
                [965, 600, 100, 100]
            ]
        );
    }

    #[test]
    fn timer_look_is_pythons() {
        for (e, l, text, scale) in [
            (0.0, -1.0, "0:00", 1.0),
            (65.3, -1.0, "1:05", 1.0),
            (10.05, 10.0, "0:10", 1.3958333333333375),
            (10.1, 10.0, "0:10", 1.5833333333333328),
            (10.3, 10.0, "0:10", 1.422707199999999),
            (10.62, 10.0, "0:10", 1.0),
            (3725.9, 3725.5, "62:05", 1.2462591999998387),
        ] {
            let (t, s) = screen_timer_look(e, l);
            assert_eq!(t, text);
            assert!((s - scale).abs() < 1e-9, "{e}: {s}");
        }
    }

    fn basis(yaw: f64, pitch: f64) -> ([f64; 3], [f64; 3], [f64; 3]) {
        let (y, p) = (yaw.to_radians(), pitch.to_radians());
        let f = [y.cos() * p.cos(), p.sin(), y.sin() * p.cos()];
        let c = |a: [f64; 3], b: [f64; 3]| {
            [
                a[1] * b[2] - a[2] * b[1],
                a[2] * b[0] - a[0] * b[2],
                a[0] * b[1] - a[1] * b[0],
            ]
        };
        let n = |v: [f64; 3]| {
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
            v.map(|x| x / l)
        };
        let s = n(c(f, [0.0, 1.0, 0.0]));
        (s, c(s, f), f)
    }

    // Python builds the view matrix with glm in float32, so its bearings
    // carry float32 rounding (about 2e-6 rad here).
    #[test]
    fn damage_bearing_is_pythons() {
        let eye = [10.0, 64.0, 20.0];
        let cases: [(f64, f64, [f64; 3], Option<f64>); 12] = [
            (0.0, 0.0, [100.0, 64.0, 20.0], Some(0.0)),
            (0.0, 0.0, [10.0, 0.0, -300.0], Some(-1.5707963267948966)),
            (0.0, 0.0, [-50.0, 200.0, 80.0], Some(2.356194490192345)),
            (0.0, 0.0, [10.5, 64.0, 20.5], None),
            (37.0, -10.0, [100.0, 64.0, 20.0], Some(-0.5767133612895005)),
            (37.0, -10.0, [10.0, 0.0, -300.0], Some(-2.2884694139160597)),
            (37.0, -10.0, [-50.0, 200.0, 80.0], Some(1.7321907048148895)),
            (-120.0, 25.0, [100.0, 64.0, 20.0], Some(1.843118996228184)),
            (-120.0, 25.0, [10.0, 0.0, -300.0], Some(0.8734385048440413)),
            (
                -120.0,
                25.0,
                [-50.0, 200.0, 80.0],
                Some(-1.6996832092338574),
            ),
            (90.0, 0.0, [100.0, 64.0, 20.0], Some(-1.5707963267948966)),
            (90.0, 0.0, [-50.0, 200.0, 80.0], Some(0.7853981633974483)),
        ];
        for (yaw, pitch, src, want) in cases {
            let (s, u, f) = basis(yaw, pitch);
            let got = damage_bearing(s, u, f, eye, src);
            match (got, want) {
                (Some(g), Some(w)) => {
                    assert!((g - w).abs() < 1e-5, "{yaw} {pitch} {src:?}: {g} vs {w}")
                }
                (g, w) => assert_eq!(g, w),
            }
        }
    }

    #[test]
    fn damage_edge_is_pythons() {
        for (b, w, h, m, x, y) in [
            (0.0, 1280.0, 720.0, 5.4, 0.0, -354.6),
            (0.7, 1280.0, 720.0, 5.4, 298.67545971220795, -354.6),
            (0.7, 800.0, 600.0, 3.0, 250.15964899753456, -297.0),
            (1.5707963267948966, 1280.0, 720.0, 5.4, 634.6, 0.0),
            (2.5, 800.0, 600.0, 3.0, 221.86562227988213, 297.0),
            (-1.2, 1280.0, 720.0, 5.4, -634.6, -246.7195147210629),
        ] {
            let (gx, gy) = damage_edge_point(b, w, h, m);
            assert!(
                (gx - x).abs() < 1e-9 && (gy - y).abs() < 1e-9,
                "{b}: {gx} {gy}"
            );
        }
    }

    #[test]
    fn health_fade_is_pythons() {
        let mut f = HealthFade::default();
        for (t, health, alpha) in [
            (0.0, 100.0, 0.5),
            (1.0, 90.0, 0.5),
            (1.7, 90.0, 0.7333333333333333),
            (2.0, 80.0, 0.8333333333333333),
            (3.6, 80.0, 0.9875),
            (5.0, 80.0, 0.8125),
            (7.6, 80.0, 0.5),
            (9.0, 80.0, 0.5),
            (9.5, 70.0, 0.5),
            (10.0, 70.0, 0.6666666666666666),
            (20.0, 70.0, 0.5),
        ] {
            let a = f.update(health, t);
            assert!((a - alpha).abs() < 1e-12, "{t}: {a} vs {alpha}");
        }
        f.set_enabled(false, 70.0);
        assert_eq!(f.update(60.0, 21.0), 1.0);
    }

    #[test]
    fn cinematic_fade_brings_the_hud_back_over_four_seconds() {
        let mut c = CinematicFade::default();
        assert_eq!(c.update(false, 0.0), 1.0);
        assert_eq!(c.update(true, 1.0), 0.0);
        assert_eq!(c.update(false, 2.0), 0.0);
        assert_eq!(c.update(false, 4.0), 0.5);
        assert_eq!(c.update(false, 6.0), 1.0);
        assert_eq!(c.update(false, 7.0), 1.0);
    }

    #[test]
    fn the_timer_fades_and_runs_on_between_ticks() {
        let mut t = TimerFade::default();
        let timer = (5.0, -1.0, "x".to_string());
        assert_eq!(
            t.shown(Some(&timer), 0.0).map(|s| (s.0, s.3)),
            Some((5.0, 0.0))
        );
        // A tenth later, the same reading: carried on, a tenth faded in.
        let s = t.shown(Some(&timer), 0.1).unwrap();
        assert!((s.0 - 5.1).abs() < 1e-12 && (s.3 - 0.1).abs() < 1e-12);
        // Carried on at most 0.2 s.
        let s = t.shown(Some(&timer), 0.5).unwrap();
        assert!((s.0 - 5.2).abs() < 1e-12);
        // Hidden: fades out as it last read.
        let s = t.shown(None, 0.6).unwrap();
        assert_eq!(s.0, 5.0);
        assert!(t.shown(None, 10.0).is_none());
    }

    #[test]
    fn fonts_resolve_by_file_stem_or_family() {
        assert_eq!(resolve_font("O.K.Retro.otf"), Some(2));
        assert_eq!(resolve_font("\"hornetdisplay-regular\""), Some(3));
        assert_eq!(resolve_font("Rushford Clean"), Some(1));
        assert_eq!(resolve_font("nothing.ttf"), None);
    }

    #[test]
    fn qt_keeps_the_aspect_as_python_scales() {
        // gun3HUD (368x448) at a 600-pixel view's height 300.
        assert_eq!(keep_aspect(368, 448, 246, 300), (246, 300));
        assert_eq!(keep_aspect(96, 96, 100, 100), (100, 100));
        assert_eq!(keep_aspect(200, 100, 100, 100), (100, 50));
    }

    #[test]
    fn smooth_scaling_averages() {
        let img = ColorImage::new(
            [2, 2],
            vec![
                Color32::WHITE,
                Color32::BLACK,
                Color32::BLACK,
                Color32::WHITE,
            ],
        );
        let s = scale_smooth(&img, 1, 1);
        assert_eq!(
            s.pixels()[0],
            Color32::from_rgba_premultiplied(128, 128, 128, 255)
        );
    }
}

// ---------------------------------------------------------------------------
// The app's side: keys and the level-complete screen's choices
// ---------------------------------------------------------------------------

impl crate::App {
    /// Play's keys for the HUD, before the pause menu's: the level-complete
    /// screen's Enter or E (continue) and Esc (cancel), and the weapon slot
    /// keys 1-5 (`_SLOT_KEYS`; not while dead). True when the key was used.
    pub(crate) fn hud_key(&mut self, k: winit::keyboard::KeyCode, repeat: bool) -> bool {
        use winit::keyboard::KeyCode;
        if self.play_hud.state.level_complete.is_some() {
            match k {
                KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::KeyE => {
                    if !repeat {
                        self.confirm_level_complete();
                    }
                    return true;
                }
                KeyCode::Escape => {
                    self.cancel_level_complete();
                    return true;
                }
                _ => {}
            }
        }
        if self.pause.is_some() || self.play_hud.state.dead {
            return false;
        }
        let slot = match k {
            KeyCode::Digit1 => 1,
            KeyCode::Digit2 => 2,
            KeyCode::Digit3 => 3,
            KeyCode::Digit4 => 4,
            KeyCode::Digit5 => 5,
            _ => return false,
        };
        if !repeat {
            self.slot = Some(slot);
        }
        true
    }

    /// `_cancel_level_complete`: the screen goes, Play carries on.
    pub(crate) fn cancel_level_complete(&mut self) {
        self.sim_home();
        if let Some(s) = self.session.as_mut() {
            s.gameplay.state.level_complete_ui = None;
        }
        self.play_hud.state.level_complete = None;
        self.play_hud.level_button = None;
    }

    /// `_confirm_level_complete`: Play goes on in the LevelChanger's map, or
    /// in a level made for it.
    pub(crate) fn confirm_level_complete(&mut self) {
        let Some(ui) = self.play_hud.state.level_complete.clone() else {
            return;
        };
        self.cancel_level_complete();
        self.follow_level_change(ui.change);
    }

    /// A left click in Play over the level-complete button (the taken
    /// mouse is at the view's middle, as Python's cursor is).
    pub(crate) fn hud_click(&mut self) -> bool {
        let (Some(button), Some(centre)) = (self.play_hud.level_button, self.play_hud.view_centre)
        else {
            return false;
        };
        if button.contains(centre) {
            self.confirm_level_complete();
        }
        true
    }
}

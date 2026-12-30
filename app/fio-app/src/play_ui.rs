//! Play's pause menu on screen (`engine/view_pause.py`,
//! `engine/pause_menu_window.py`) and the editor's mouse look
//! (`QtGameView.set_editor_freelook`, `engine/logic_editor.py`).
//!
//! The menu's pages and cursor are `fio_app::pause_menu`; here the app
//! opens and closes it (the world pauses, the mouse is freed), draws its
//! floating window over the 3D view on the blurred, dimmed paused frame, and
//! carries out what its rows ask.

use crate::App;
use egui::{pos2, vec2, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, StrokeKind};
use fio_app::menu_tabs;
use fio_app::pause_menu::{self, Act, Item, Page, PageKind, PauseMenu, SliderKey};
use std::time::{Duration, Instant};
use winit::keyboard::KeyCode;

/// `PauseMenuWindow`'s metrics.
const ROW_H: f32 = 44.0;
const GAP: f32 = 8.0;
const PAD: f32 = 12.0;
const NOTICE_H: f32 = 26.0;
const WIDTH: f32 = 380.0;
const HEADER_H: f32 = 25.0;
const ROW_FONT: f32 = 22.0;
const NOTICE_FONT: f32 = 17.0;
const TITLE_FONT: f32 = 17.0;
const ORANGE: Color32 = Color32::from_rgb(240, 128, 0);
const GREEN: Color32 = Color32::from_rgb(120, 200, 80);
/// The floating windows' chrome (`floating_windows.DEFAULT_THEME`): the
/// pause window is drawn focused, so its bar is `header_active`.
const BACKGROUND: Color32 = Color32::from_rgba_unmultiplied_const(0x14, 0x14, 0x19, 235);
const BORDER: Color32 = Color32::from_rgb(0x50, 0x50, 0x5a);

/// Editor mouse look (`LogicEditor`): degrees a pixel, units a second, and
/// Shift's factor.
pub(crate) const EDITOR_MOUSE_SENSITIVITY: f32 = 0.15;
pub(crate) const EDITOR_CAMERA_SPEED: f32 = 300.0;
pub(crate) const EDITOR_CAMERA_FAST_MULT: f32 = 2.5;

/// The pause menu's state beyond its pages: the backdrop and its fade, and
/// where its window was last left (`_pause_window_pos`).
#[derive(Default)]
pub(crate) struct PauseFx {
    pub backdrop: Option<egui::TextureHandle>,
    /// (start, from, to) of the running fade.
    pub fade: Option<(Instant, f32, f32)>,
    /// Window corner, relative to the 3D view.
    pub pos: Option<egui::Vec2>,
    pub collapsed: bool,
    /// The menu is open because the game asked to quit (`quitgame`).
    asked: bool,
    /// When the player last said No to that, and whether the game has been
    /// told that it may not ask yet.
    pub no: Option<(Instant, bool)>,
}

/// How long after a No a game may not ask again.
pub(crate) const ASK_AGAIN: Duration = Duration::from_secs(10);

impl PauseFx {
    /// `_pause_fade_level`: how far the backdrop shows, 0..1; a finished
    /// fade out drops it.
    pub fn level(&mut self, open: bool) -> f32 {
        match self.fade {
            None => {
                if open || self.backdrop.is_some() {
                    1.0
                } else {
                    0.0
                }
            }
            Some((t0, from, to)) => {
                let t = t0.elapsed().as_secs_f32();
                let level = pause_menu::fade_level(from, to, t);
                if t >= pause_menu::FADE_SECONDS {
                    self.fade = None;
                    if to <= 0.0 {
                        self.backdrop = None;
                    }
                }
                level
            }
        }
    }
    pub fn fading(&self) -> bool {
        self.fade.is_some()
    }
}

/// Whether `k` drives the camera in a look (`QtGameView._DRIVE_KEYS`).
pub(crate) fn drive_key(k: KeyCode) -> bool {
    matches!(
        k,
        KeyCode::KeyW | KeyCode::KeyA | KeyCode::KeyS | KeyCode::KeyD | KeyCode::Space | KeyCode::KeyC
    )
}

impl App {
    /// `open_pause_menu`: the world pauses, the mouse is freed, and the
    /// frame on screen (the game alone) becomes the blurred backdrop.
    pub(crate) fn open_pause(&mut self) {
        if !self.playing() || self.pause.is_some() {
            return;
        }
        let mut level = self.pause_fx.level(false);
        if self.pause_fx.backdrop.is_none() {
            self.pause_fx.backdrop = self.grab_backdrop();
            level = 0.0;
        }
        self.pause_fx.fade = Some((Instant::now(), level, 1.0));
        self.pause = Some(PauseMenu::new(self.pause_root_page()));
        self.keys.clear();
        self.grab(false);
        self.request_redraw();
    }

    /// `close_pause_menu`: play on; discard the blurred capture immediately,
    /// then fade the dimming off the live game frame.
    pub(crate) fn close_pause(&mut self) {
        if self.pause.take().is_none() {
            return;
        }
        if self.ui.console_overlay && self.console_held() {
            self.close_console_overlay();
        }
        if std::mem::take(&mut self.pause_fx.asked) {
            self.pause_fx.no = Some((Instant::now(), false));
        }
        let level = self.pause_fx.level(true);
        // The captured frame is only for the paused menu. Keeping it over
        // live gameplay during the resume fade causes a visible ghost image.
        self.pause_fx.backdrop = None;
        self.pause_fx.fade = Some((Instant::now(), level, 0.0));
        self.keys.clear();
        // The clock restarts now: the paused time is not played.
        self.last = Instant::now();
        if self.playing() {
            self.want_grab = true;
        }
        self.request_redraw();
    }

    /// Leaving Play drops the menu and its backdrop at once.
    pub(crate) fn drop_pause(&mut self) {
        self.pause = None;
        self.pause_fx.fade = None;
        self.pause_fx.backdrop = None;
        self.pause_fx.asked = false;
    }

    fn grab_backdrop(&mut self) -> Option<egui::TextureHandle> {
        let cap = self.gfx_home()?.read_target(0)?;
        let (rgba, w, h) =
            pause_menu::blurred_backdrop(&cap.rgba, cap.width, cap.height, pause_menu::BLUR_FACTOR);
        let image = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
        Some(self.egui_ctx.load_texture("pause-backdrop", image, egui::TextureOptions::LINEAR))
    }

    /// Resume, Save, Load, Options, then Exit (`_pause_root_page`).
    /// In kiosk mode the last row is Quit, which asks first. A game with a
    /// menu of its own (a GUI that Escape opens) has a row for it, by the
    /// name of its package.
    fn pause_root_page(&self) -> Page {
        let exit = if self.kiosk.on {
            Item::act("Quit", Act::Open(PageKind::Quit))
        } else {
            Item::act("Exit to Editor", Act::Exit)
        };
        let mut rows = vec![
            Item::act("Resume", Act::Resume),
            Item::act("Save Game", Act::Open(PageKind::Save)),
            Item::act("Load Game", Act::Open(PageKind::Load)),
            Item::act("Options", Act::Open(PageKind::Options)),
            exit,
        ];
        if self.shares_play() {
            // (The world goes on, and is no one's to save alone.)
            rows.drain(1..3);
        }
        if self.session.as_ref().is_some_and(|s| s.has_own_menu()) && !self.follows_play() {
            rows.insert(1, Item::act(self.game_title(), Act::GameMenu));
        }
        Page::new("Paused", rows)
    }

    /// What the game's own menu goes by: the name of its package.
    pub(crate) fn game_title(&self) -> String {
        let title = self.package.as_ref().map_or("", |p| p.title.trim());
        if title.is_empty() { "Game Menu" } else { title }.into()
    }

    /// A click in Play on the `Fio` tab of the game's own menu: the pause
    /// menu. Whether it was one.
    pub(crate) fn fio_tab_click(&mut self) -> bool {
        let on = self.pause.is_none() && self.gui_over.on_fio_tab();
        if on {
            self.open_pause();
        }
        on
    }

    fn pause_page(&self, kind: PageKind) -> Page {
        let s = &self.ui.settings;
        match kind {
            PageKind::Save | PageKind::Load => self.slots_page(kind == PageKind::Save),
            PageKind::Options => Page::new(
                "Options",
                vec![
                    Item::slider("Sound", SliderKey::Sound, s.audio_volume("sound_volume"), 0, 100, 5),
                    Item::slider("Music", SliderKey::Music, s.audio_volume("music_volume"), 0, 100, 5),
                    Item::act("Video", Act::Open(PageKind::Video)),
                ],
            ),
            PageKind::Video => {
                let current = s.kiosk_window_mode();
                let items = fio_app::settings::Settings::KIOSK_WINDOW_MODES
                    .iter()
                    .enumerate()
                    .map(|(i, m)| Item::act(*m, Act::VideoMode(i)).checked(*m == current))
                    .collect();
                Page::new("Video", items)
            }
            // `exit_kiosk_mode`'s question, on the menu itself (Back, or
            // Esc, is its No).
            PageKind::Quit => Page::new(
                "Quit game and return to editor?",
                vec![Item::act("Quit Game", Act::QuitGame)],
            ),
        }
    }

    pub(crate) fn pause_act(&mut self, act: Act) {
        match act {
            Act::Resume => self.close_pause(),
            // (Up already: it is back in front.)
            Act::GameMenu => {
                self.close_pause();
                self.gui_play.open();
            }
            Act::Open(kind) => {
                let page = self.pause_page(kind);
                if let Some(m) = self.pause.as_mut() {
                    m.push(page);
                }
            }
            Act::SaveSlot(n) => self.run_slot(n, true),
            Act::LoadSlot(n) => self.run_slot(n, false),
            Act::Back => {}
            Act::VideoMode(i) => {
                self.set_kiosk_mode(fio_app::settings::Settings::KIOSK_WINDOW_MODES[i]);
                // The page shows the new choice checked.
                if let Some(m) = self.pause.as_mut() {
                    let sel = m.selected();
                    m.back();
                    let page = self.pause_page(PageKind::Video);
                    let m = self.pause.as_mut().unwrap();
                    m.push(page);
                    m.select(sel);
                }
            }
            Act::Exit => {
                self.drop_pause();
                self.toggle_play();
            }
            Act::QuitGame => {
                self.drop_pause();
                self.toggle_play();
                self.exit_kiosk();
            }
        }
    }

    /// The pause menu, open on kiosk mode's question.
    pub(crate) fn ask_quit_game(&mut self) {
        if self.ui.console_overlay {
            self.close_console_overlay();
        }
        self.open_pause();
        let page = self.pause_page(PageKind::Quit);
        if let Some(m) = self.pause.as_mut() {
            if m.page().title != page.title {
                m.push(page);
            }
        }
    }

    /// `quitgame` (Rust only): Quit as a game's own menu has it. It only
    /// ever asks, with the pause menu's question, whose Yes stops Play and
    /// leaves kiosk mode; Fio stays open. A game's question begins on Back,
    /// comes in no one's way, and after a No not again for a while.
    pub(crate) fn cmd_quit_game(&mut self, from_map: bool) {
        if !self.require_play("quitgame") {
            return;
        }
        if from_map {
            let busy = self.ui.console_overlay || self.console_pick.is_some() || !matches!(self.ui.dialog, crate::ui::Dialog::None);
            if busy || self.pause_fx.asked {
                return;
            }
            if let Some((_, told)) = self.pause_fx.no.as_mut().filter(|(at, _)| at.elapsed() < ASK_AGAIN) {
                if !std::mem::replace(told, true) {
                    self.log("Info", format!("quitgame: the player said No; it asks again after {} seconds", ASK_AGAIN.as_secs()));
                }
                return;
            }
            self.pause_fx.asked = true;
        }
        self.ask_quit_game();
        if let Some(m) = self.pause.as_mut().filter(|_| from_map) {
            m.select(m.page().items.len() - 1);
        }
    }

    fn pause_slider(&mut self, change: Option<(SliderKey, i32)>) {
        if let Some((key, value)) = change {
            let key = match key {
                SliderKey::Sound => "sound_volume",
                SliderKey::Music => "music_volume",
            };
            if let Err(e) = self.ui.settings.set_audio_volume(key, value) {
                self.ui.status = format!("Could not save the volume: {e}");
            }
            self.apply_audio_volumes();
        }
    }

    /// Play's keys before the game gets them (`handle_pause_menu_key`).
    /// True when the key was used (every key is, while the menu is open).
    pub(crate) fn pause_key(&mut self, k: KeyCode, repeat: bool) -> bool {
        let Some(m) = self.pause.as_mut() else {
            if k == KeyCode::Escape && !repeat {
                if self.play_hud.state.death.is_some() {
                    // The death screen's Esc leaves Play, as before the
                    // menu. (A map without one has the menu.)
                    self.toggle_play();
                } else {
                    self.open_pause();
                }
                return true;
            }
            return false;
        };
        match k {
            KeyCode::Escape => {
                if !repeat && !m.back() {
                    self.close_pause();
                }
            }
            KeyCode::ArrowUp | KeyCode::KeyW => m.move_by(-1),
            KeyCode::ArrowDown | KeyCode::KeyS => m.move_by(1),
            KeyCode::ArrowLeft | KeyCode::KeyA => {
                let c = m.adjust(-1);
                self.pause_slider(c);
            }
            KeyCode::ArrowRight | KeyCode::KeyD => {
                let c = m.adjust(1);
                self.pause_slider(c);
            }
            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space | KeyCode::KeyE => {
                if !repeat {
                    if let Some(act) = m.activate(None) {
                        self.pause_act(act);
                    }
                }
            }
            _ => {}
        }
        self.request_redraw();
        true
    }

    /// The blurred, dimmed paused game and the menu's window over the 3D view
    /// (`_draw_pause_menu`). During resume, only the live view's dimming fades.
    pub(crate) fn pause_overlay(&mut self, ui: &mut egui::Ui, view: Rect) {
        let open = self.pause.is_some();
        let level = self.pause_fx.level(open);
        if !open && self.pause_fx.backdrop.is_none() && level <= 0.0 {
            return;
        }
        let painter = ui.painter_at(view);
        let mut dim = 170.0;
        if let Some(t) = &self.pause_fx.backdrop {
            let tint = Color32::from_white_alpha((level * 255.0).round() as u8);
            painter.image(t.id(), view, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
            dim = 110.0;
        }
        painter.rect_filled(view, 0.0, Color32::from_black_alpha((dim * level) as u8));
        if self.pause_fx.fading() {
            ui.ctx().request_repaint();
        }
        if open {
            self.pause_window(ui, view);
        }
    }

    fn pause_window(&mut self, ui: &mut egui::Ui, view: Rect) {
        let Some(menu) = self.pause.as_ref() else { return };
        let rows = menu.page().items.len() as f32;
        let notice = if menu.notice.is_empty() { 0.0 } else { NOTICE_H };
        let body = PAD * 2.0 + notice + rows * ROW_H + (rows - 1.0).max(0.0) * GAP;
        let full_h = HEADER_H + if self.pause_fx.collapsed { 0.0 } else { body };
        // centre_in on first opening, then where it was left; clamp_to.
        let off = self.pause_fx.pos.unwrap_or_else(|| {
            vec2(((view.width() - WIDTH) / 2.0).max(5.0).floor(), ((view.height() - full_h) / 2.0).max(5.0).floor())
        });
        let off = vec2(
            off.x.min((view.width() - WIDTH - 5.0).max(5.0)).max(5.0),
            off.y.min((view.height() - HEADER_H - 5.0).max(5.0)).max(5.0),
        );
        self.pause_fx.pos = Some(off);
        let win = Rect::from_min_size(view.min + off, vec2(WIDTH, full_h));
        let painter = ui.painter_at(view);
        painter.rect(win, 0.0, BACKGROUND, Stroke::new(1.0, BORDER), StrokeKind::Inside);
        let header = Rect::from_min_size(win.min, vec2(WIDTH, HEADER_H));
        let [r, g, b] = self.ui.settings.colours.header_active();
        painter.rect_filled(header, 0.0, Color32::from_rgb(r, g, b));
        painter.line_segment(
            [pos2(win.min.x, win.min.y + HEADER_H), pos2(win.max.x, win.min.y + HEADER_H)],
            Stroke::new(1.0, BORDER),
        );
        let white = Color32::WHITE;
        painter.text(
            pos2(header.min.x + 10.0, header.center().y),
            Align2::LEFT_CENTER,
            &menu.page().title,
            FontId::proportional(TITLE_FONT),
            white,
        );
        let arrow = Rect::from_min_size(pos2(win.max.x - 50.0, win.min.y), vec2(25.0, HEADER_H));
        let close = Rect::from_min_size(pos2(win.max.x - 25.0, win.min.y), vec2(25.0, HEADER_H));
        let small = FontId::proportional(12.0);
        let arrow_glyph = if self.pause_fx.collapsed { "▶" } else { "▼" };
        painter.text(arrow.center(), Align2::CENTER_CENTER, arrow_glyph, small.clone(), white);
        painter.text(close.center(), Align2::CENTER_CENTER, "[X]", small, white);

        let id = ui.scope_id().with("pause-window");
        // The title bar drags the window; [X] resumes; the arrow collapses.
        let bar = ui.interact(header, id.with("bar"), Sense::click_and_drag());
        if bar.clicked() {
            if let Some(p) = bar.interact_pointer_pos() {
                if close.contains(p) {
                    self.close_pause();
                    return;
                }
                if arrow.contains(p) {
                    self.pause_fx.collapsed = !self.pause_fx.collapsed;
                }
            }
        }
        if bar.dragged() {
            self.pause_fx.pos = Some(off + bar.drag_delta());
        }
        // The game's own menu has a tab on this one, as this has on that.
        if self.session.as_ref().is_some_and(|s| s.has_own_menu()) {
            let at = ui.input(|i| i.pointer.hover_pos());
            let title = self.game_title();
            let tab = menu_tabs::draw(&painter, view, win, &title, menu_tabs::Up::Fio, at);
            if ui.interact(tab, id.with("game-tab"), Sense::click()).clicked() {
                self.pause_act(Act::GameMenu);
                return;
            }
        }
        if self.pause_fx.collapsed {
            return;
        }
        let x = win.min.x;
        let mut top = win.min.y + HEADER_H + PAD;
        let menu = self.pause.as_ref().unwrap();
        if !menu.notice.is_empty() {
            painter.text(
                pos2(win.center().x, top + (NOTICE_H - 4.0) / 2.0),
                Align2::CENTER_CENTER,
                &menu.notice,
                FontId::proportional(NOTICE_FONT),
                GREEN,
            );
            top += NOTICE_H;
        }
        let row_w = WIDTH - 2.0 * PAD;
        let selected = menu.selected();
        let mut rows: Vec<(Rect, Option<Rect>)> = Vec::new();
        for (index, item) in menu.page().items.iter().enumerate() {
            let row = Rect::from_min_size(pos2(x + PAD, top + index as f32 * (ROW_H + GAP)), vec2(row_w, ROW_H));
            let on = index == selected && item.enabled;
            let (pen, fill) = if on {
                (ORANGE, Color32::from_rgba_unmultiplied(70, 45, 20, 235))
            } else {
                (Color32::from_rgb(110, 110, 110), Color32::from_rgba_unmultiplied(35, 35, 35, 220))
            };
            painter.rect(row, 0.0, fill, Stroke::new(2.0, pen), StrokeKind::Middle);
            let colour = if item.enabled { white } else { Color32::from_rgb(120, 120, 120) };
            let text = if item.checked { format!("●  {}", item.label) } else { item.label.clone() };
            let font = FontId::proportional(ROW_FONT);
            let mut bar_rect = None;
            if let Some(s) = &item.slider {
                painter.text(pos2(row.min.x + 14.0, row.center().y), Align2::LEFT_CENTER, text, font.clone(), colour);
                let bar = Rect::from_min_size(
                    pos2(row.min.x + (row_w / 3.0).floor(), row.center().y - 5.0),
                    vec2((row_w / 2.0).floor(), 10.0),
                );
                painter.rect_filled(bar, 0.0, Color32::from_rgb(80, 80, 80));
                let fill_w = (bar.width() * s.fraction()).floor();
                painter.rect_filled(Rect::from_min_size(bar.min, vec2(fill_w, bar.height())), 0.0, GREEN);
                painter.text(
                    pos2(row.max.x - 6.0, row.center().y),
                    Align2::RIGHT_CENTER,
                    s.value.to_string(),
                    font,
                    white,
                );
                bar_rect = Some(bar);
            } else {
                painter.text(row.center(), Align2::CENTER_CENTER, text, font, colour);
            }
            rows.push((row, bar_rect));
        }
        // Mouse: hovering selects an enabled row; a press on a slider's bar
        // (and a drag along it) sets it; a click on any other row runs it
        // (`_hover_pause_menu`, `_click_pause_menu`).
        let mut act = None;
        let mut change = None;
        for (index, (row, bar)) in rows.into_iter().enumerate() {
            let r = ui.interact(row, id.with(("row", index)), Sense::click_and_drag());
            let m = self.pause.as_mut().unwrap();
            let enabled = m.page().items[index].enabled;
            let pointer: Option<Pos2> = r.hover_pos().or(r.interact_pointer_pos());
            if r.hovered() && enabled && m.selected() != index && ui.input(|i| i.pointer.delta() != egui::Vec2::ZERO) {
                m.select(index);
            }
            if let (Some(bar), Some(p)) = (bar, pointer) {
                if r.is_pointer_button_down_on() && (bar.contains(p) || r.dragged()) {
                    change = m.set_fraction(index, (p.x - bar.min.x) / bar.width());
                }
            } else if r.clicked() {
                act = m.activate(Some(index));
            }
        }
        self.pause_slider(change);
        if let Some(a) = act {
            self.pause_act(a);
        }
    }

    /// One frame of editor mouse look's movement (`LogicEditor.tick`):
    /// W/S along the ground, A/D across, Space up, C down; Shift runs.
    pub(crate) fn editor_look_move(&mut self, dt: f32) {
        let k = |c| self.keys.contains(&c);
        let (sy, cy) = self.cam.yaw.sin_cos();
        let forward = [cy, 0.0, sy];
        let right = [-sy, 0.0, cy];
        let mut d = [0.0f32; 3];
        let mut add = |v: [f32; 3], s: f32| {
            for i in 0..3 {
                d[i] += v[i] * s;
            }
        };
        if k(KeyCode::KeyW) {
            add(forward, 1.0);
        }
        if k(KeyCode::KeyS) {
            add(forward, -1.0);
        }
        if k(KeyCode::KeyA) {
            add(right, -1.0);
        }
        if k(KeyCode::KeyD) {
            add(right, 1.0);
        }
        if k(KeyCode::Space) {
            add([0.0, 1.0, 0.0], 1.0);
        }
        if k(KeyCode::KeyC) {
            add([0.0, 1.0, 0.0], -1.0);
        }
        let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        if len > 0.001 {
            let mut speed = EDITOR_CAMERA_SPEED;
            if k(KeyCode::ShiftLeft) || k(KeyCode::ShiftRight) {
                speed *= EDITOR_CAMERA_FAST_MULT;
            }
            for i in 0..3 {
                self.cam.pos[i] += d[i] / len * speed * dt;
            }
        }
    }

    /// Editor mouse look's turn (`LogicEditor.tick`): 0.15 degrees a pixel,
    /// the pitch held within 89 degrees of level.
    pub(crate) fn editor_look_turn(&mut self, dx: f64, dy: f64) {
        let s = EDITOR_MOUSE_SENSITIVITY.to_radians();
        self.cam.yaw += dx as f32 * s;
        let lim = 89f32.to_radians();
        self.cam.pitch = (self.cam.pitch - dy as f32 * s).clamp(-lim, lim);
    }
}

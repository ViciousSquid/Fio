//! File > Settings...: a port of the Python editor's `SettingsWindow`
//! (`editor/SettingsWindow.py`): the same six tabs, group boxes, controls,
//! keys and buttons, laid out as its Qt layouts lay them out, drawn with
//! `qt`'s look-alike widgets. One addition, in the Editor tab: Layout
//! ("Hammer-inspired" / "Radiant-inspired"). Values are edited in a
//! `Form` and written to settings.ini only by OK, which puts it all in
//! force at once (Python restarts for some of it).

use crate::qt::ShowDialog;
use crate::qt::{self, columns, group_frame, halves, Rows, GROUP_BOTTOM, GROUP_LEFT, GROUP_TOP};
use crate::sysmon_ui::SysMon;
use crate::App;
use egui::{pos2, vec2, Color32, Id, Rect, Sense, Stroke, StrokeKind};
use fio_app::monster_looks::{Look, CHARACTERS};
use fio_app::settings::{self as st, Field, Form, ViewLayout, SETTINGS_TABS, TOOLTIP_CHOICES};
use fio_app::texture_budget::{by_hand, size, Budget, MB};
use fio_entities::core_types::{helmets_of, HELMETS};

/// The Python window's size (618 x 553), plus the Layout group.
const W: f32 = 618.0;
const LAYOUT_GROUP_H: f32 = GROUP_TOP + 62.0 + GROUP_BOTTOM;
const H: f32 = 553.0 + LAYOUT_GROUP_H + 8.0 + CHECK_H + 6.0;
const COMBO_H: f32 = 30.0;
const SPIN_H: f32 = 28.0;
const CHECK_H: f32 = 22.0;
const NOTE_H: f32 = 18.0;
/// "Texture Memory": two boxes and two lines.
const TEXTURES_H: f32 = 2.0 * COMBO_H + 2.0 * NOTE_H + 3.0 * 6.0;
const CACHE_BORDER: Color32 = Color32::from_rgb(0xC8, 0x50, 0x3C);
/// One change Auto-Detect suggests: `value` for `[Renderer] key`.
#[derive(Clone)]
struct Offer {
    key: &'static str,
    value: String,
    name: &'static str,
    /// Its value now, and the one suggested, in words.
    now: String,
    then: String,
    why: &'static str,
}

enum Prompt {
    /// Auto-Detect: one Yes/No per suggested change, as Python asks.
    Offer {
        offers: Vec<Offer>,
        at: usize,
        reason: String,
    },
    Info {
        title: &'static str,
        text: String,
    },
}

pub(crate) struct SettingsWin {
    pub form: Form,
    pub tab: usize,
    cache_text: String,
    /// Whose character the Appearance tab shows, and its pictures: four
    /// characters, then three helmets, each with the look it shows.
    player: usize,
    looks: [Option<(Look, egui::TextureHandle)>; 11],
    prompt: Option<Prompt>,
}

impl SettingsWin {
    /// They were another renderer's.
    pub(crate) fn forget_pictures(&mut self) {
        self.looks = Default::default();
    }

    pub fn new(form: Form) -> SettingsWin {
        SettingsWin {
            form,
            tab: 0,
            cache_text: format!("On disk: {}", st::size_text(st::disk_cache_bytes())),
            player: 0,
            looks: Default::default(),
            prompt: None,
        }
    }
}

fn field(section: &str, key: &str) -> &'static Field {
    SETTINGS_TABS
        .iter()
        .flat_map(|t| t.groups.iter())
        .flat_map(|g| g.fields.iter())
        .find(|f| match f {
            Field::Check {
                section: s, key: k, ..
            }
            | Field::Int {
                section: s, key: k, ..
            }
            | Field::Percent {
                section: s, key: k, ..
            }
            | Field::Choice {
                section: s, key: k, ..
            }
            | Field::Text {
                section: s, key: k, ..
            } => *s == section && *k == key,
            _ => false,
        })
        .unwrap_or_else(|| panic!("no settings field {section}.{key}"))
}

/// A group box's contents rect.
fn inner(g: Rect) -> Rect {
    Rect::from_min_max(
        pos2(g.min.x + GROUP_LEFT, g.min.y + GROUP_TOP),
        pos2(g.max.x - GROUP_LEFT, g.max.y - GROUP_BOTTOM),
    )
}

fn group_h(content: f32) -> f32 {
    GROUP_TOP + content + GROUP_BOTTOM
}

pub(crate) fn png_rgba(bytes: &[u8]) -> Option<egui::ColorImage> {
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (info.width as usize, info.height as usize);
    let px = &buf[..info.buffer_size()];
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => px.to_vec(),
        png::ColorType::Rgb => px.chunks(3).flat_map(|c| [c[0], c[1], c[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => px
            .chunks(2)
            .flat_map(|c| [c[0], c[0], c[0], c[1]])
            .collect(),
        png::ColorType::Grayscale => px.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    Some(egui::ColorImage::from_rgba_unmultiplied([w, h], &rgba))
}

/// The widgets bound to the form, by settings key.
struct Bound<'a> {
    ui: &'a mut egui::Ui,
    form: &'a mut Form,
}

impl Bound<'_> {
    fn id(&self, section: &str, key: &str) -> Id {
        sid(("settings", section.to_string(), key.to_string()))
    }

    fn check(&mut self, r: Rect, section: &str, key: &str) {
        let f = field(section, key);
        let Field::Check { label, .. } = *f else {
            unreachable!()
        };
        let mut on = self.form.checked(f);
        let id = self.id(section, key);
        if qt::check(self.ui, r, id, &mut on, label).clicked() {
            self.form.set_checked(f, on);
        }
    }

    fn spin(&mut self, r: Rect, section: &str, key: &str, step: i64) {
        let Field::Int {
            min,
            max,
            suffix,
            default,
            ..
        } = *field(section, key)
        else {
            unreachable!()
        };
        let mut v = self.form.get(section, key).parse().unwrap_or(default);
        let id = self.id(section, key);
        qt::spin(self.ui, r, id, &mut v, min, max, step, suffix);
        self.form.set(section, key, v.to_string());
    }

    fn combo(&mut self, r: Rect, section: &str, key: &str) {
        let Field::Choice { options, .. } = *field(section, key) else {
            unreachable!()
        };
        let mut stored = self.form.get(section, key).to_string();
        // A renderer stored under another name (Advanced's old `HD_High`,
        // Classic's `Forward`) shows as the renderer it names.
        if (section, key) == ("Renderer", "renderer") {
            stored = fio_app::renderers::normalise(&stored).name().to_string();
        }
        let mut i = options.iter().position(|(o, _)| *o == stored).unwrap_or(0);
        let labels: Vec<&str> = options.iter().map(|o| o.1).collect();
        let id = self.id(section, key);
        if qt::combo(self.ui, r, id, &mut i, &labels) {
            self.form.set(section, key, options[i].0.to_string());
        }
    }

    /// A 0-100 slider and its "N%" label (`_volume_slider`, Tool Brush
    /// Opacity).
    fn percent(&mut self, r: Rect, section: &str, key: &str) {
        let mut v: i64 = self.form.get(section, key).parse().unwrap_or(0);
        let c = columns(r, &[None, Some(36.0)], 6.0);
        let id = self.id(section, key);
        qt::slider(self.ui, c[0], id, &mut v);
        self.form.set(section, key, v.to_string());
        qt::label(self.ui, c[1], &format!("{v}%"), qt::p().text);
    }

    /// A `QFormLayout` row: the label, then `width` of the rest (None: all).
    fn form_row(&mut self, r: Rect, label_w: f32, text: &str) -> Rect {
        qt::label(
            self.ui,
            Rect::from_min_max(r.min, pos2(r.min.x + label_w, r.max.y)),
            text,
            qt::p().text,
        );
        Rect::from_min_max(pos2(r.min.x + label_w, r.min.y), r.max)
    }

    fn text_w(&self, t: &str) -> f32 {
        qt::text_width(self.ui, t, &qt::font(self.ui))
    }
}

impl App {
    /// File > Settings...: opens the window on the file's current values.
    pub(crate) fn open_settings(&mut self) {
        self.ui.settings_win = Some(SettingsWin::new(self.ui.settings.form()));
    }

    pub(crate) fn settings_window(&mut self, ctx: &egui::Context) {
        let Some(mut win) = self.ui.settings_win.take() else {
            return;
        };
        let mut open = true;
        let mut close = false;
        let mut accept = false;
        egui::Window::new("Settings")
            .id(sid("settings-window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .frame(
                egui::Frame::window(&ctx.global_style())
                    .fill(qt::p().window)
                    .inner_margin(0.0)
                    .corner_radius(0.0),
            )
            .default_pos(ctx.content_rect().center() - vec2(W, H) * 0.5)
            .show_dialog(ctx, |ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(W, H), Sense::hover());
                ui.painter().rect_filled(rect, 0.0, qt::p().window);
                let o = rect.min;
                let titles: Vec<&str> = SETTINGS_TABS.iter().map(|t| t.title).collect();
                let th = qt::tab_bar(
                    ui,
                    o + vec2(9.0, 9.0),
                    sid("settings-tabs"),
                    &titles,
                    &mut win.tab,
                );
                let pane = Rect::from_min_max(
                    o + vec2(9.0, 8.0 + th),
                    pos2(o.x + W - 9.0, o.y + H - 54.0),
                );
                ui.painter().rect_stroke(
                    pane,
                    0.0,
                    Stroke::new(1.0, qt::p().border),
                    StrokeKind::Inside,
                );
                let page =
                    Rect::from_min_max(pane.min + vec2(12.0, 12.0), pane.max - vec2(11.0, 11.0));
                match win.tab {
                    0 => self.editor_tab(ui, page, &mut win),
                    1 => display_tab(ui, page, &mut win),
                    2 => play_modes_tab(ui, page, &mut win),
                    3 => mouse_tab(ui, page, &mut win),
                    4 => appearance_tab(ui, page, &mut win, &self.root),
                    _ => {
                        let textures = self.scene.textures.as_ref().map(TextureUse::of);
                        advanced_tab(ui, page, &mut win, textures.as_ref());
                    }
                }
                let cancel = Rect::from_min_size(
                    pos2(o.x + W - 10.0 - 82.0, o.y + H - 42.0),
                    vec2(82.0, 28.0),
                );
                let ok = cancel.translate(vec2(-88.0, 0.0));
                if qt::button(ui, ok, sid("settings-ok"), "OK", true).clicked() {
                    accept = true;
                }
                if qt::button(ui, cancel, sid("settings-cancel"), "Cancel", false).clicked() {
                    close = true;
                }
            });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && win.prompt.is_none() {
            close = true;
        }
        self.settings_prompt(ctx, &mut win);
        if accept {
            self.accept_settings(&win.form);
            close = true;
        }
        if open && !close {
            self.ui.settings_win = Some(win);
        }
    }

    /// OK: `form` in settings.ini, and in force.
    pub(crate) fn accept_settings(&mut self, form: &Form) {
        let layout_was = self.ui.settings.layout;
        let sysmon_was = SysMon::from_ini(&self.ui.settings.read_text()).on;
        match self.ui.settings.save_form(form) {
            Ok(()) => {
                self.ui.status = format!("Saved {}", self.ui.settings.path.display());
                // The HUD's `[Display]` settings, its runtime style kept.
                let fresh = crate::hud::Look::from_ini(&self.ui.settings.read_text());
                self.scene.sprites.look =
                    fio_app::sprites::PickupLook::from_ini(&self.ui.settings.read_text());
                self.scene.looks = self.player_looks();
                if self.ui.settings.prefs.preload_assets {
                    self.scene.precache(&self.ed.world);
                }
                let look = &mut self.play_hud.look;
                (
                    look.show_hud,
                    look.show_fps,
                    look.damage_indicators,
                    look.opacity,
                ) = (
                    fresh.show_hud,
                    fresh.show_fps,
                    fresh.damage_indicators,
                    fresh.opacity,
                );
                if self.ui.settings.layout != layout_was {
                    self.layout_changed();
                }
                // `apply_renderer_setting`, then the anisotropy.
                self.set_renderer(self.ui.settings.renderer, Some(self.ui.settings.anisotropy));
                self.apply_audio_volumes();
                self.apply_kiosk_window();
                self.apply_vsync();
                if let Some(t) = self.scene.textures.as_mut() {
                    t.set_budget(t.budget.chosen(&self.ui.settings.read_text()));
                }
                self.apply_prefs();
                self.read_autosave_settings();
                let text = self.ui.settings.read_text();
                crate::qt::set_font_size(&self.egui_ctx, self.ui.settings.font_size);
                self.split.read_turn(&text);
                let sysmon = SysMon::from_ini(&text);
                if sysmon.on != sysmon_was {
                    let was = std::mem::replace(&mut self.sysmon, sysmon);
                    self.sysmon.memory = was.memory;
                }
            }
            Err(e) => self.ui.status = format!("Settings not saved: {e}"),
        }
    }

    /// The window's message boxes.
    fn settings_prompt(&mut self, ctx: &egui::Context, win: &mut SettingsWin) {
        let Some(prompt) = win.prompt.take() else {
            return;
        };
        let mut keep = true;
        let (title, text) = match &prompt {
            Prompt::Offer { offers, at, reason } => {
                let Offer {
                    name,
                    now,
                    then,
                    why,
                    ..
                } = &offers[*at];
                let ask = match offers[*at].key {
                    "texture_memory" => format!("Set {name} to {then}?"),
                    _ => format!("Turn {name} {then}?"),
                };
                (
                    format!("Auto-Detect Best Settings ({} of {})", at + 1, offers.len()),
                    format!("Detected: {reason}\n\nSuggested: {name} {then} (now {now})\nWhy: {why}.\n\n{ask}"),
                )
            }
            Prompt::Info { title, text } => (title.to_string(), text.clone()),
        };
        egui::Window::new(title)
            .id(sid("settings-prompt"))
            .collapsible(false)
            .resizable(false)
            .order(egui::Order::Foreground)
            .frame(
                egui::Frame::window(&ctx.global_style())
                    .fill(qt::p().window)
                    .corner_radius(0.0),
            )
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            // Opened from the Settings window: a child dialog.
            .show_child_dialog(ctx, |ui| {
                ui.label(egui::RichText::new(&text).color(qt::p().text));
                ui.add_space(10.0);
                let labels: &[&str] = match prompt {
                    Prompt::Offer { .. } => &["Yes", "No"],
                    Prompt::Info { .. } => &["OK"],
                };
                let (row, _) = ui.allocate_exact_size(
                    vec2(ui.available_width().max(90.0 * labels.len() as f32), 28.0),
                    Sense::hover(),
                );
                let mut x = row.max.x;
                let mut clicked = None;
                for (i, l) in labels.iter().enumerate().rev() {
                    let r = Rect::from_min_size(pos2(x - 82.0, row.min.y), vec2(82.0, 28.0));
                    x -= 88.0;
                    if qt::button(
                        ui,
                        r,
                        sid(("prompt", i)),
                        l,
                        i + 1 == labels.len() && labels.len() > 1,
                    )
                    .clicked()
                    {
                        clicked = Some(i);
                    }
                }
                if let Some(i) = clicked {
                    keep = false;
                    match &prompt {
                        Prompt::Offer { offers, at, reason } => {
                            if i == 0 {
                                let offer = &offers[*at];
                                win.form.set("Renderer", offer.key, offer.value.clone());
                            }
                            if at + 1 < offers.len() {
                                win.prompt = Some(Prompt::Offer {
                                    offers: offers.clone(),
                                    at: at + 1,
                                    reason: reason.clone(),
                                });
                            }
                        }
                        Prompt::Info { .. } => {}
                    }
                }
            });
        if keep {
            win.prompt = Some(prompt);
        }
    }

    fn editor_tab(&mut self, ui: &mut egui::Ui, page: Rect, win: &mut SettingsWin) {
        let mut rows = Rows::new(page, 8.0);
        let mut b = Bound {
            ui,
            form: &mut win.form,
        };

        let g = rows.row(LAYOUT_GROUP_H);
        group_frame(b.ui, g, "Layout", qt::p().border);
        let [hammer, radiant] = halves(inner(g));
        for (r, layout, title, detail) in [
            (
                hammer,
                ViewLayout::Hammer,
                "Hammer-inspired",
                "Four views at once, in a square",
            ),
            (
                radiant,
                ViewLayout::Radiant,
                "Radiant-inspired",
                "One 2D view, with tabs",
            ),
        ] {
            if layout_choice(b.ui, r, layout, b.form.layout == layout, title, detail) {
                b.form.layout = layout;
            }
        }

        let g = rows.row(group_h(SPIN_H));
        group_frame(b.ui, g, "Autosave", qt::p().border);
        let c = columns(inner(g), &[None, None, None], 6.0);
        b.check(c[0], "Editor", "autosave_enabled");
        qt::label(b.ui, c[1], "Interval (min):", qt::p().text);
        b.spin(c[2], "Editor", "autosave_interval", 1);

        let g = rows.row(group_h(CHECK_H * 3.0 + 12.0));
        group_frame(b.ui, g, "3D View", qt::p().border);
        let mut r = Rows::new(inner(g), 6.0);
        let [a, c2] = halves(r.row(CHECK_H));
        b.check(a, "Display", "sync_selection");
        b.check(c2, "Display", "click_select_3d");
        let [a, c2] = halves(r.row(CHECK_H));
        b.check(a, "Display", "hide_hidden_lights");
        b.check(c2, "Display", "place_camera_at_player_start");
        let row = r.row(CHECK_H);
        let lw = b.text_w("Tool Brush Opacity:") + 6.0;
        let rest = b.form_row(row, lw, "Tool Brush Opacity:");
        b.percent(rest, "Display", "ToolOpacity");

        let tt = rows.row(group_h(COMBO_H));
        group_frame(b.ui, tt, "Tooltips", qt::p().border);
        let labels: Vec<&str> = TOOLTIP_CHOICES.iter().map(|c| c.0).collect();
        qt::combo(
            b.ui,
            inner(tt),
            sid("settings-tooltips"),
            &mut b.form.tooltips,
            &labels,
        );

        let g = rows.row(group_h(CHECK_H));
        group_frame(b.ui, g, "2D Views", qt::p().border);
        let [a, c2] = halves(inner(g));
        b.check(a, "Display", "show_connections");
        b.check(c2, "Display", "locked_not_selectable_2d");

        let g = rows.row(group_h(CHECK_H + 6.0 + COMBO_H));
        group_frame(b.ui, g, "Cache", CACHE_BORDER);
        let mut r = Rows::new(inner(g), 6.0);
        let row = r.row(CHECK_H);
        b.check(row, "Editor", "preload_assets");
        let tip = "Off: a map opens at once, and what it shows is loaded as it is seen. For very large maps or textures.\n\
                   Until a picture has loaded it is a question mark.";
        b.ui.interact(row, sid("settings-preload-tip"), Sense::hover())
            .on_hover_text(tip);
        let row = r.row(COMBO_H);
        let cache_lw = b.text_w("Max size:") + 6.0;
        let c = columns(row, &[None, Some(cache_lw), Some(117.0), Some(100.0)], 6.0);
        qt::label(b.ui, c[0], &win.cache_text, qt::p().text);
        qt::label(b.ui, c[1], "Max size:", qt::p().text);
        b.spin(c[2], "Editor", "cache_limit_mb", 256);
        if qt::button(
            b.ui,
            c[3],
            sid("settings-clear-cache"),
            "Clear Cache",
            false,
        )
        .clicked()
        {
            win.cache_text = format!("Cleared {}", st::size_text(st::clear_caches()));
        }
    }
}

/// Settings > Editor > Layout: one choice, a thumbnail button styled as
/// the Appearance tab's characters (2 px #555 border, #4A6B73 on hover, 3 px
/// #F08000 when chosen), its name and a line of detail beside it. Returns
/// whether it was clicked.
fn layout_choice(
    ui: &mut egui::Ui,
    r: Rect,
    layout: ViewLayout,
    chosen: bool,
    title: &str,
    detail: &str,
) -> bool {
    let thumb = Rect::from_min_size(r.min, vec2(100.0, r.height()));
    let resp = ui.interact(r, sid(("layout-choice", layout.as_str())), Sense::click());
    let p = ui.painter();
    p.rect_filled(thumb, 0.0, Color32::from_rgb(0x1e, 0x1f, 0x22));
    draw_layout_thumb(p, thumb.shrink(5.0), layout);
    let (w, c) = if chosen {
        (3.0, qt::p().accent)
    } else if resp.hovered() {
        (2.0, qt::p().off_hover)
    } else {
        (2.0, qt::p().border)
    };
    p.rect_stroke(thumb, 0.0, Stroke::new(w, c), StrokeKind::Inside);
    let tx = thumb.max.x + 10.0;
    let title_font = if chosen { qt::bold(ui) } else { qt::font(ui) };
    let text = Rect::from_min_max(pos2(tx, r.min.y + 4.0), r.max);
    p.text(
        text.min,
        egui::Align2::LEFT_TOP,
        title,
        title_font,
        qt::p().text,
    );
    let lh = qt::font(ui).size * 1.3;
    qt::note(
        ui,
        Rect::from_min_max(pos2(tx, text.min.y + lh + 2.0), r.max),
        detail,
        qt::p().note,
    );
    resp.clicked()
}

/// A miniature of the layout: Hammer, the 3D view, Top, Front and Side in a
/// square, Properties and the Asset Browser beside them; Radiant, the 3D view beside the tabbed 2D view.
fn draw_layout_thumb(p: &egui::Painter, r: Rect, layout: ViewLayout) {
    let view3d = Color32::from_rgb(0x3a, 0x48, 0x50);
    let grid = Color32::from_rgb(0x2b, 0x2b, 0x2b);
    let line = Color32::from_rgb(0x50, 0x50, 0x50);
    let bar = Color32::from_rgb(0x3c, 0x3f, 0x41);
    let view2d = |rr: Rect| {
        p.rect_filled(rr, 0.0, grid);
        let mut x = rr.min.x + 4.0;
        while x < rr.max.x {
            p.vline(x, rr.y_range(), Stroke::new(1.0, line));
            x += 5.0;
        }
        let mut y = rr.min.y + 4.0;
        while y < rr.max.y {
            p.hline(rr.x_range(), y, Stroke::new(1.0, line));
            y += 5.0;
        }
    };
    let (cx, gap) = (r.center().x, 2.0);
    let left = Rect::from_min_max(r.min, pos2(cx - gap, r.max.y));
    let right = Rect::from_min_max(pos2(cx + gap, r.min.y), r.max);
    match layout {
        ViewLayout::Hammer => {
            // The four views, each with its own title bar, and the panels.
            let side = r.max.x - r.width() * 0.24;
            let views = Rect::from_min_max(r.min, pos2(side - 2.0, r.max.y));
            let c = views.center();
            let row = |y0: f32, y1: f32| {
                [(views.min.x, c.x - 1.0), (c.x + 1.0, views.max.x)]
                    .map(|(a, b)| Rect::from_min_max(pos2(a, y0), pos2(b, y1)))
            };
            let [a, b] = row(views.min.y, c.y - 1.0);
            let [d, e] = row(c.y + 1.0, views.max.y);
            let panes = [a, b, d, e];
            for (y0, y1) in [(r.min.y, c.y - 1.0), (c.y + 1.0, r.max.y)] {
                p.rect_filled(
                    Rect::from_min_max(pos2(side, y0), pos2(r.max.x, y1)),
                    0.0,
                    bar,
                );
            }
            for (i, w) in panes.into_iter().enumerate() {
                p.rect_filled(
                    Rect::from_min_max(w.min, pos2(w.max.x, w.min.y + 5.0)),
                    0.0,
                    bar,
                );
                let body = Rect::from_min_max(pos2(w.min.x, w.min.y + 5.0), w.max);
                if i == 0 {
                    p.rect_filled(body, 0.0, view3d);
                } else {
                    view2d(body);
                }
            }
        }
        ViewLayout::Radiant => {
            p.rect_filled(left, 0.0, view3d);
            let tabs_h = 6.0;
            let split = right.min.y + right.height() * 2.0 / 3.0;
            let tw = right.width() / 3.0;
            for t in 0..3 {
                let tr = Rect::from_min_size(
                    pos2(right.min.x + tw * t as f32, right.min.y),
                    vec2(tw - 1.0, tabs_h),
                );
                p.rect_filled(tr, 0.0, if t == 0 { qt::p().accent } else { bar });
            }
            view2d(Rect::from_min_max(
                pos2(right.min.x, right.min.y + tabs_h),
                pos2(right.max.x, split - 1.0),
            ));
            let props = Rect::from_min_max(pos2(right.min.x, split + 1.0), right.max);
            p.rect_filled(props, 0.0, bar);
            for k in 0..3 {
                let y = props.min.y + 4.0 + 4.0 * k as f32;
                if y < props.max.y - 1.0 {
                    p.hline(
                        props.min.x + 3.0..=props.max.x - 3.0,
                        y,
                        Stroke::new(1.0, line),
                    );
                }
            }
        }
    }
}

fn display_tab(ui: &mut egui::Ui, page: Rect, win: &mut SettingsWin) {
    let mut rows = Rows::new(page, 8.0);
    let mut b = Bound {
        ui,
        form: &mut win.form,
    };
    for pair in [
        [Some("show_fps"), Some("always_show_sysmon")],
        [Some("high_dpi_scaling"), Some("big_toolbar_buttons")],
    ] {
        let h = halves(rows.row(CHECK_H));
        for (r, k) in h.into_iter().zip(pair) {
            if let Some(k) = k {
                b.check(r, "Display", k);
            }
        }
    }
    let row = rows.row(COMBO_H);
    let (fl, sl) = (b.text_w("UI Font Size:"), b.text_w("UI Scale:"));
    let c = columns(
        row,
        &[
            Some(fl),
            Some(65.0),
            Some(10.0),
            Some(sl),
            Some(182.0),
            None,
        ],
        6.0,
    );
    qt::label(b.ui, c[0], "UI Font Size:", qt::p().text);
    b.spin(c[1].shrink2(vec2(0.0, 1.0)), "Display", "font_size", 1);
    qt::label(b.ui, c[3], "UI Scale:", qt::p().text);
    b.combo(c[4], "Display", "ui_scale");
    let g = rows.row(group_h(CHECK_H));
    group_frame(b.ui, g, "Connection Visualization", qt::p().border);
    b.check(inner(g), "Display", "animate_connections");
    let adv = Rect::from_min_max(pos2(page.min.x, page.max.y - 58.0), page.max);
    let clicked = b.ui.scope(|ui| {
        if let Some(f) = ui.style_mut().text_styles.get_mut(&egui::TextStyle::Body) {
            f.size *= 1.2;
        }
        qt::button(
            ui,
            adv,
            sid("settings-advanced"),
            "Advanced Graphics Settings...",
            false,
        )
        .clicked()
    });
    if clicked.inner {
        win.tab = 5;
    }
}

fn play_modes_tab(ui: &mut egui::Ui, page: Rect, win: &mut SettingsWin) {
    let mut rows = Rows::new(page, 8.0);
    let mut b = Bound {
        ui,
        form: &mut win.form,
    };
    let g = rows.row(group_h(COMBO_H + 6.0 + CHECK_H));
    group_frame(b.ui, g, "Gameplay", qt::p().border);
    let mut r = Rows::new(inner(g), 6.0);
    let (pl, gl) = (b.text_w("Physics:"), b.text_w("Gore:"));
    let c = columns(
        r.row(COMBO_H),
        &[
            Some(pl),
            Some(180.0),
            Some(10.0),
            Some(gl),
            Some(180.0),
            None,
        ],
        6.0,
    );
    qt::label(b.ui, c[0], "Physics:", qt::p().text);
    b.combo(c[1], "Settings", "physics_mode");
    qt::label(b.ui, c[3], "Gore:", qt::p().text);
    b.combo(c[4], "Settings", "gore");
    let [a, c2] = halves(r.row(CHECK_H));
    b.check(a, "Display", "show_hud");
    b.check(c2, "Settings", "restore_world_on_stop");

    let desc = st::save_mode_desc(b.form.get("Settings", "save_mode"));
    let g = rows.row(group_h(COMBO_H + 6.0 + 20.0));
    group_frame(b.ui, g, "Play-session Save Mode", qt::p().border);
    let mut r = Rows::new(inner(g), 6.0);
    let lw = b.text_w("Default save mode:") + 6.0;
    let rest = b.form_row(r.row(COMBO_H), lw, "Default save mode:");
    b.combo(rest, "Settings", "save_mode");
    qt::label(b.ui, r.row(20.0), desc, qt::p().note);

    let g = rows.row(group_h(CHECK_H * 2.0 + 6.0));
    group_frame(b.ui, g, "Audio", qt::p().border);
    let mut r = Rows::new(inner(g), 6.0);
    let lw = b.text_w("Sound volume:").max(b.text_w("Music volume:")) + 6.0;
    for (label, key) in [
        ("Sound volume:", "sound_volume"),
        ("Music volume:", "music_volume"),
    ] {
        let rest = b.form_row(r.row(CHECK_H), lw, label);
        b.percent(rest, "Audio", key);
    }
    let [a, c] = halves(rows.row(CHECK_H));
    b.check(a, "Kiosk", "launch_in_editor");
    b.check(c, "Settings", "run_game_code");
}

fn mouse_tab(ui: &mut egui::Ui, page: Rect, win: &mut SettingsWin) {
    let mut rows = Rows::new(page, 8.0);
    let mut b = Bound {
        ui,
        form: &mut win.form,
    };
    let g = rows.row(group_h(CHECK_H));
    group_frame(b.ui, g, "Mouse", qt::p().border);
    let [a, c] = halves(inner(g));
    b.check(a, "Controls", "invert_mouse");
    b.check(c, "Controls", "middle_click_drag");
}

/// What marks the chosen ones of a player's: orange, and Player 2's green.
/// At rest, and under the pointer.
fn player_colours(player: usize) -> [Color32; 2] {
    match player {
        0 => [qt::p().accent, qt::p().accent_hover],
        _ => [
            Color32::from_rgb(0x3F, 0xA3, 0x48),
            Color32::from_rgb(0x4C, 0xB5, 0x55),
        ],
    }
}

/// One picture to choose by, its name under it; those not chosen are faint,
/// less so under the pointer. `mark` frames the chosen. Whether it was clicked.
fn look_choice(
    ui: &mut egui::Ui,
    r: Rect,
    id: Id,
    picture: Option<&egui::TextureHandle>,
    name: &str,
    chosen: bool,
    mark: Color32,
) -> bool {
    let resp = ui.interact(r, id, Sense::click());
    let mut p = ui.painter().clone();
    if !chosen {
        p.multiply_opacity(if resp.hovered() { 0.85 } else { 0.65 });
    }
    p.rect_filled(r, 0.0, Color32::from_rgb(0x55, 0x56, 0x60));
    let area = Rect::from_min_max(r.min + vec2(4.0, 4.0), r.max - vec2(4.0, 20.0));
    if let Some(t) = picture {
        let size = t.resolution_vec2();
        let k = (area.width() / size.x).min(area.height() / size.y);
        let img = Rect::from_center_size(area.center(), size * k);
        p.image(
            t.id(),
            img,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    let font = if chosen { qt::bold(ui) } else { qt::font(ui) };
    p.text(
        pos2(r.center().x, r.max.y - 11.0),
        egui::Align2::CENTER_CENTER,
        name,
        font,
        Color32::WHITE,
    );
    let (w, c) = if chosen {
        (3.0, mark)
    } else if resp.hovered() {
        (2.0, qt::p().off_hover)
    } else {
        (2.0, qt::p().border)
    };
    p.rect_stroke(r, 0.0, Stroke::new(w, c), StrokeKind::Inside);
    resp.clicked()
}

/// Settings > Appearance > Character (Rust only, for Python's glasses): who
/// each player is.
fn character_group(
    ui: &mut egui::Ui,
    rows: &mut Rows,
    win: &mut SettingsWin,
    root: &std::path::Path,
) {
    let g = rows.row(group_h(26.0 + 6.0 + 146.0 + 6.0 + 92.0));
    group_frame(ui, g, "Character", qt::p().border);
    let mut r = Rows::new(inner(g), 6.0);
    let top = columns(r.row(26.0), &[Some(90.0), Some(90.0), Some(4.0), None], 4.0);
    for (i, name) in ["Player 1", "Player 2"].into_iter().enumerate() {
        if qt::button_in(
            ui,
            top[i],
            sid(("character-player", i)),
            name,
            win.player == i,
            player_colours(i),
        )
        .clicked()
        {
            win.player = i;
        }
    }
    qt::label(
        ui,
        top[3],
        "How others, mirrors and the outside cameras see you.",
        qt::p().note,
    );
    let [mark, _] = player_colours(win.player);
    let keys = Look::keys(win.player);
    let [v, h, t] = keys.map(|k| win.form.get("Appearance", k).to_string());
    let look = Look::of_player(win.player, [&v, &h, &t]);
    // A picture is made again only when what it shows changes.
    let mut picture = |slot: usize, shown: Look, pose: &str, size: [u32; 2]| {
        let slot = &mut win.looks[slot];
        if slot.as_ref().is_none_or(|(was, _)| *was != shown) {
            *slot = shown
                .portrait(root, pose, size, size[0] == size[1])
                .map(|img| {
                    let size = [img.width() as usize, img.height() as usize];
                    let img = egui::ColorImage::from_rgba_unmultiplied(size, &img);
                    (
                        shown,
                        ui.ctx()
                            .load_texture("character", img, egui::TextureOptions::LINEAR),
                    )
                });
        }
        slot.as_ref().map(|(_, t)| t.clone())
    };
    // The character, each in what he comes with (the chosen one as he is, and
    // walking at the game's pace).
    let cells = columns(r.row(146.0), &[None; 3], 6.0);
    let who = |i: usize| CHARACTERS[i].0;
    let shown = |i: usize| Look {
        tint: look.tint,
        ..Look::new(who(i), "", "")
    };
    let at = ui.input(|i| i.time) * fio_sim::play_camera::WALK_FPS;
    let step = at as usize % 4;
    let men: Vec<_> = (0..CHARACTERS.len())
        .map(|i| match who(i) == look.variant {
            true => picture(7 + step, look, &format!("walk_{}", step + 1), [160, 240]),
            false => picture(i, shown(i), "idle", [160, 240]),
        })
        .collect();
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_secs_f64(
            ((1.0 - at.fract()) / fio_sim::play_camera::WALK_FPS).max(0.01),
        ));
    let can = helmets_of(look.variant);
    let cells2 = columns(
        r.row(92.0),
        &[Some(92.0), Some(92.0), Some(92.0), None],
        6.0,
    );
    let mut heads = Vec::new();
    for (i, (helmet, _)) in HELMETS.iter().enumerate() {
        if can.len() > 1 && can.contains(helmet) {
            heads.push((
                *helmet,
                picture(4 + i, Look { helmet, ..look }, "idle", [140, 140]),
            ));
        }
    }
    for (i, cell) in cells.iter().enumerate() {
        if look_choice(
            ui,
            *cell,
            sid(("character", i)),
            men[i].as_ref(),
            CHARACTERS[i].1,
            who(i) == look.variant,
            mark,
        ) {
            win.form.set("Appearance", keys[0], who(i).to_string());
            win.form
                .set("Appearance", keys[1], helmets_of(who(i))[0].to_string());
        }
    }
    for (i, (helmet, tex)) in heads.iter().enumerate() {
        let name = if *helmet == "<None>" {
            "No helmet"
        } else {
            helmet
        };
        if look_choice(
            ui,
            cells2[i],
            sid(("helmet", i)),
            tex.as_ref(),
            name,
            *helmet == look.helmet,
            mark,
        ) {
            win.form.set("Appearance", keys[1], helmet.to_string());
        }
    }
    if look.colour().is_some() {
        let side = Rows::new(cells2[3], 6.0)
            .row(26.0)
            .translate(vec2(10.0, 8.0));
        qt::label(ui, side, "Suit Colour:", qt::p().text);
        let at = Rect::from_min_size(side.min + vec2(0.0, 30.0), vec2(200.0, 32.0));
        let mut rgb = look.tint;
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at).id_salt("suit-colour"));
        qt::colour_button(&mut child, &mut rgb, true);
        if rgb != look.tint {
            win.form.set(
                "Appearance",
                keys[2],
                format!("#{:02x}{:02x}{:02x}", rgb[0], rgb[1], rgb[2]),
            );
        }
    }
}

fn appearance_tab(ui: &mut egui::Ui, page: Rect, win: &mut SettingsWin, root: &std::path::Path) {
    let mut rows = Rows::new(page, 8.0);
    character_group(ui, &mut rows, win, root);
    let mut b = Bound {
        ui,
        form: &mut win.form,
    };
    let note_h = 40.0;
    let g = rows.row(group_h(note_h + 6.0 + COMBO_H));
    group_frame(b.ui, g, "Pickups", qt::p().border);
    let mut r = Rows::new(inner(g), 6.0);
    qt::note(
        b.ui,
        r.row(note_h),
        "How weapon pickups look in the world. Flat without Rotates is\nthe classic look.",
        qt::p().note,
    );
    let pl = b.text_w("Pickup style:");
    let c = columns(
        r.row(COMBO_H),
        &[Some(pl), Some(180.0), Some(10.0), None],
        6.0,
    );
    qt::label(b.ui, c[0], "Pickup style:", qt::p().text);
    b.combo(c[1], "Appearance", "pickup_style");
    b.check(c[3], "Appearance", "pickup_rotates");

    let g = rows.row(group_h(SPIN_H));
    group_frame(b.ui, g, "Player 2 (Split-Screen)", qt::p().border);
    let tl = b.text_w("Turn Sensitivity:");
    let c = columns(inner(g), &[Some(tl), Some(95.0), None], 6.0);
    qt::label(b.ui, c[0], "Turn Sensitivity:", qt::p().text);
    b.spin(c[1], "Controls", "p2_turn_sensitivity", 1);
}

/// What the Advanced tab tells of the textures' memory.
struct TextureUse {
    budget: Budget,
    /// Bytes: the map's textures, and Advanced's material maps.
    held: [u64; 2],
    /// Textures and material maps, and those kept smaller than they are.
    count: usize,
    smaller: [usize; 2],
}

impl TextureUse {
    fn of(t: &fio_app::textures::Textures) -> TextureUse {
        let (count, smaller) = t.how_many();
        TextureUse {
            budget: t.budget.clone(),
            held: t.held(),
            count,
            smaller: [smaller, t.maps_use.1],
        }
    }

    fn line(&self) -> String {
        let ([textures, maps], [small, maps_small]) = (self.held, self.smaller);
        let mut line = format!("In use: {}", size(textures));
        if maps > 0 {
            line += &format!(", material maps {}", size(maps));
        }
        line += &format!(". Shrunk: {small} of {} textures", self.count);
        if maps_small > 0 {
            line += &format!(", {maps_small} maps");
        }
        line + "."
    }
}

/// The sizes offered, in MB.
const BUDGETS: [u64; 9] = [256, 512, 1024, 1536, 2048, 3072, 4096, 6144, 8192];

/// The budget's choices, as stored and as shown: automatic, some sizes, and
/// the one in the file if it is another.
fn budgets(stored: &str, budget: Option<&Budget>) -> Vec<(String, String)> {
    let auto = match budget {
        Some(b) => format!("Automatic: {} ({})", size(b.auto), b.found),
        None => "Automatic".to_string(),
    };
    let mut sizes = BUDGETS.to_vec();
    if let Some(bytes) = by_hand(stored) {
        sizes.push(bytes / MB);
        sizes.sort_unstable();
        sizes.dedup();
    }
    let sizes = sizes.into_iter().map(|mb| (mb.to_string(), size(mb * MB)));
    std::iter::once(("auto".to_string(), auto))
        .chain(sizes)
        .collect()
}

/// The place in `choices` of the budget `stored`.
fn budget_at(choices: &[(String, String)], stored: &str) -> usize {
    let mb = by_hand(stored).map(|b| (b / MB).to_string());
    let at = choices.iter().position(|(v, _)| Some(v) == mb.as_ref());
    at.unwrap_or(0)
}

/// "Texture Memory": the budget, how small textures may get for it, and what
/// the open map makes of it.
fn texture_memory_group(b: &mut Bound, g: Rect, textures: Option<&TextureUse>) {
    group_frame(b.ui, g, "Texture Memory", qt::p().border);
    let mut r = Rows::new(inner(g), 6.0);
    let smallest = "Shrink to no less than:";
    let lw = b.text_w(smallest) + 6.0;
    let rest = b.form_row(r.row(COMBO_H), lw, "Budget:");
    let stored = b.form.get("Renderer", "texture_memory").to_string();
    let choices = budgets(&stored, textures.map(|t| &t.budget));
    let mut i = budget_at(&choices, &stored);
    let labels: Vec<&str> = choices.iter().map(|c| c.1.as_str()).collect();
    let id = b.id("Renderer", "texture_memory");
    if qt::combo(b.ui, rest, id, &mut i, &labels) {
        b.form
            .set("Renderer", "texture_memory", choices[i].0.clone());
    }
    let rest = b.form_row(r.row(COMBO_H), lw, smallest);
    b.combo(rest, "Renderer", "texture_smallest");
    let Some(t) = textures else { return };
    qt::label(b.ui, r.row(NOTE_H), &t.line(), qt::p().text);
    // Detail that is gone is read again only at the next start.
    let ini = format!(
        "[Renderer]\ntexture_memory = {}\ntexture_smallest = {}\n",
        b.form.get("Renderer", "texture_memory"),
        b.form.get("Renderer", "texture_smallest"),
    );
    let new = t.budget.chosen(&ini);
    let more = new.total > t.budget.total || new.smallest > t.budget.smallest;
    let (note, colour) = if more && t.smaller != [0, 0] {
        (
            "What is shrunk now gets its detail back when Fio is started again.",
            Color32::from_rgb(0xFF, 0xA5, 0x00),
        )
    } else {
        (
            "When the budget is full the largest textures are shrunk first, step by step.",
            qt::p().text,
        )
    };
    qt::label(b.ui, r.row(NOTE_H), note, colour);
}

fn advanced_tab(
    ui: &mut egui::Ui,
    page: Rect,
    win: &mut SettingsWin,
    textures: Option<&TextureUse>,
) {
    let mut rows = Rows::new(page, 8.0);
    let (low_power, reason) = st::detect_low_power();
    let mut b = Bound {
        ui,
        form: &mut win.form,
    };
    let g = rows.row(group_h(COMBO_H));
    group_frame(b.ui, g, "Texture Filtering", qt::p().border);
    let lw = b.text_w("Anisotropy:") + 6.0;
    let rest = b.form_row(inner(g), lw, "Anisotropy:");
    b.combo(rest, "Renderer", "anisotropy");

    let g = rows.row(group_h(TEXTURES_H));
    texture_memory_group(&mut b, g, textures);

    let row = rows.row(CHECK_H);
    b.check(row, "Display", "vsync");

    let g = rows.row(group_h(COMBO_H));
    group_frame(b.ui, g, "Window Mode (Fullscreen Mode F1)", qt::p().border);
    let lw = b.text_w("Display Mode:") + 6.0;
    let rest = b.form_row(inner(g), lw, "Display Mode:");
    b.combo(rest, "Kiosk", "window_mode");

    if b.form.get("Kiosk", "window_mode") == "Windowed" {
        let g = rows.row(group_h(SPIN_H * 2.0 + 6.0));
        group_frame(b.ui, g, "Resolution (Windowed Only)", qt::p().border);
        let mut r = Rows::new(inner(g), 6.0);
        let lw = b.text_w("Height:") + 6.0;
        let rest = b.form_row(r.row(SPIN_H), lw, "Width:");
        b.spin(rest, "Kiosk", "res_width", 1);
        let rest = b.form_row(r.row(SPIN_H), lw, "Height:");
        b.spin(rest, "Kiosk", "res_height", 1);
    }

    let g = rows.row(group_h(COMBO_H));
    group_frame(b.ui, g, "Renderer", qt::p().border);
    let lw = b.text_w("Default renderer:") + 6.0;
    let rest = b.form_row(inner(g), lw, "Default renderer:");
    b.combo(rest, "Renderer", "renderer");

    let g = rows.row(group_h(20.0 + 6.0 + CHECK_H + 6.0 + 29.0));
    group_frame(b.ui, g, "Renderer Performance", qt::p().border);
    let mut r = Rows::new(inner(g), 6.0);
    // Python's "✓ reason" / "⚠️ reason - optimizations recommended"; the
    // bundled font has neither glyph, so the mark is drawn.
    let (text, colour) = if low_power {
        (
            format!("{reason} - optimizations recommended"),
            Color32::from_rgb(0xFF, 0xA5, 0x00),
        )
    } else {
        (reason.to_string(), Color32::from_rgb(0x90, 0xEE, 0x90))
    };
    let row = r.row(20.0);
    let m = pos2(row.min.x + 6.0, row.center().y);
    let mark = if low_power {
        vec![
            m + vec2(0.0, -6.0),
            m + vec2(6.0, 5.0),
            m + vec2(-6.0, 5.0),
            m + vec2(0.0, -6.0),
        ]
    } else {
        vec![
            m + vec2(-5.0, 0.0),
            m + vec2(-1.5, 3.5),
            m + vec2(5.0, -4.0),
        ]
    };
    b.ui.painter().line(mark, Stroke::new(1.5, colour));
    qt::label(
        b.ui,
        Rect::from_min_max(pos2(row.min.x + 16.0, row.min.y), row.max),
        &text,
        colour,
    );
    let [a, c] = halves(r.row(CHECK_H));
    b.check(a, "Renderer", "lowpower_mode");
    b.check(c, "Renderer", "shadows_enabled");
    if qt::button(
        b.ui,
        r.row(29.0),
        sid("settings-autodetect"),
        "Auto-Detect Best Settings",
        false,
    )
    .clicked()
    {
        // `_auto_detect_settings_for`: offer only what differs.
        // (Shadows are never offered off: `shadow_maps::read_settings`.)
        let light = if low_power {
            "a smaller light budget, for low-power hardware"
        } else {
            "the full light budget"
        };
        let all = [
            ("lowpower_mode", low_power, "Low-power Mode", light),
            (
                "shadows_enabled",
                true,
                "Dynamic Shadows",
                "shadows are part of the picture on any hardware",
            ),
        ];
        let word = |on: bool| if on { "ON" } else { "OFF" }.to_string();
        let mut offers: Vec<Offer> = all
            .into_iter()
            .filter(|o| win_checked(b.form, o.0) != o.1)
            .map(|(key, on, name, why)| Offer {
                key,
                value: if on { "True" } else { "False" }.into(),
                name,
                now: word(!on),
                then: word(on),
                why,
            })
            .collect();
        // What was found at start; a budget chosen by hand stays unless the
        // answer is Yes.
        let mut reason = reason.to_string();
        if let Some(t) = textures {
            reason += &format!("; {}", t.budget.found);
            if let Some(now) = by_hand(b.form.get("Renderer", "texture_memory")) {
                offers.push(Offer {
                    key: "texture_memory",
                    value: "auto".into(),
                    name: "Texture budget",
                    now: size(now),
                    then: format!("Automatic, {}", size(t.budget.auto)),
                    why: "what this machine can give",
                });
            }
        }
        win.prompt = Some(if offers.is_empty() {
            Prompt::Info { title: "Auto-Detect Best Settings", text: format!("Detected: {reason}\n\nThe current settings already suit it; nothing to change.") }
        } else {
            Prompt::Offer {
                offers,
                at: 0,
                reason,
            }
        });
    }
}

fn win_checked(form: &Form, key: &str) -> bool {
    form.checked(field("Renderer", key))
}

/// A fixed id for this window's widgets.
fn sid(salt: impl std::hash::Hash + std::fmt::Debug) -> Id {
    Id::NULL.with(egui::IdSalt::new(salt))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The budget in settings.ini is shown and kept whatever it is, and
    /// "Automatic" says what that comes to here.
    #[test]
    fn a_budget_chosen_by_hand_is_kept() {
        let budget = Budget {
            found: "integrated graphics, 16 GB memory".into(),
            ..Budget::of(2731 * MB)
        };
        let choices = budgets("auto", Some(&budget));
        assert_eq!(
            choices[0],
            (
                "auto".into(),
                "Automatic: 2.7 GB (integrated graphics, 16 GB memory)".into()
            )
        );
        assert_eq!(choices.len(), 1 + BUDGETS.len());
        assert_eq!(budget_at(&choices, "auto"), 0);
        assert_eq!(choices[budget_at(&choices, "512")].1, "512 MB");
        let choices = budgets("700", Some(&budget));
        assert_eq!(
            choices[budget_at(&choices, "700")],
            ("700".into(), "700 MB".into())
        );
        // Written again as it was, by OK on another tab.
        let ini = "[Renderer]\ntexture_memory = 700\ntexture_smallest = 128\n";
        let out = Form::load(ini).apply(ini);
        assert!(out.starts_with(ini), "{out}");
        assert_eq!(Form::load("").get("Renderer", "texture_memory"), "auto");
        assert_eq!(Form::load("").get("Renderer", "texture_smallest"), "256");
    }

    #[test]
    fn what_the_map_uses_is_told() {
        let mut t = TextureUse {
            budget: Budget::default(),
            held: [225 * MB, 0],
            count: 220,
            smaller: [0, 0],
        };
        assert_eq!(t.line(), "In use: 225 MB. Shrunk: 0 of 220 textures.");
        (t.held[1], t.smaller) = (60 * MB, [12, 30]);
        assert_eq!(
            t.line(),
            "In use: 225 MB, material maps 60 MB. Shrunk: 12 of 220 textures, 30 maps."
        );
    }
}

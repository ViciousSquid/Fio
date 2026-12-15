//! Widgets drawn as the Python editor's Qt controls look under its
//! stylesheets (`editor_styles.CONTROL_STYLESHEET`, `main.dark_stylesheet`,
//! and a dialog's own sheet such as `SettingsWindow._apply_stylesheet`), for
//! ports of its dialogs. Every widget takes the rect Qt's layout would give
//! it, so a dialog is laid out as its Python `QLayout`s are.

use egui::{
    pos2, vec2, Align2, Color32, FontFamily, FontId, Id, Rect, Response, Sense, Stroke, StrokeKind,
    Ui,
};

pub const WINDOW: Color32 = Color32::from_rgb(0x2b, 0x2b, 0x2b);
pub const FIELD: Color32 = Color32::from_rgb(0x3c, 0x3f, 0x41);
pub const BORDER: Color32 = Color32::from_rgb(0x55, 0x55, 0x55);
pub const TEXT: Color32 = Color32::from_rgb(0xe0, 0xe0, 0xe0);
pub const DIM_TEXT: Color32 = Color32::from_rgb(0xcc, 0xcc, 0xcc);
pub const NOTE: Color32 = Color32::from_rgb(0x9f, 0xb7, 0xb5);
pub const TEAL: Color32 = Color32::from_rgb(0x42, 0x5f, 0x5d);
pub const TEAL_HOVER: Color32 = Color32::from_rgb(0x4a, 0x6b, 0x73);
pub const ORANGE: Color32 = Color32::from_rgb(0xF0, 0x80, 0x00);
pub const ORANGE_HOVER: Color32 = Color32::from_rgb(0xFF, 0x8C, 0x00);
pub const HOVER: Color32 = Color32::from_rgb(0x4b, 0x4d, 0x4d);
pub const SUB_BUTTON: Color32 = Color32::from_rgb(0x44, 0x44, 0x44);
pub const POPUP: Color32 = Color32::from_rgb(0x30, 0x32, 0x34);

/// The bundled editor fonts (`editor/desktop_style.py`: "Fio UI", derived
/// from Selawik), as egui's proportional family and a "bold" family, at the
/// user's `[Display] font_size` in points (Qt: 96 px per 72 pt). Missing
/// files leave egui's own fonts.
pub fn install_fonts(ctx: &egui::Context, root: &std::path::Path, points: f32) {
    let dir = root.join("assets/fonts/editor");
    let read = |f: &str| std::fs::read(dir.join(f)).ok();
    let mut defs = egui::FontDefinitions::default();
    if let (Some(regular), Some(bold)) = (read("FioUI-Regular.ttf"), read("FioUI-Bold.ttf")) {
        defs.font_data.insert(
            "Fio UI".into(),
            std::sync::Arc::new(egui::FontData::from_owned(regular)),
        );
        defs.font_data.insert(
            "Fio UI Bold".into(),
            std::sync::Arc::new(egui::FontData::from_owned(bold)),
        );
        defs.families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .insert(0, "Fio UI".into());
        let mut b = vec!["Fio UI Bold".to_string()];
        b.extend(
            defs.families[&FontFamily::Proportional]
                .iter()
                .skip(1)
                .cloned(),
        );
        defs.families.insert(FontFamily::Name("bold".into()), b);
    } else {
        let p = defs.families[&FontFamily::Proportional].clone();
        defs.families.insert(FontFamily::Name("bold".into()), p);
    }
    ctx.set_fonts(defs);
    let px = points * 96.0 / 72.0;
    ctx.all_styles_mut(|s| {
        use egui::TextStyle::*;
        for (style, size) in [
            (Body, px),
            (Button, px),
            (Small, px * 0.8),
            (Heading, px * 1.3),
        ] {
            if let Some(f) = s.text_styles.get_mut(&style) {
                f.size = size;
            }
        }
    });
}

pub fn font(ui: &Ui) -> FontId {
    egui::TextStyle::Body.resolve(ui.style())
}

pub fn bold(ui: &Ui) -> FontId {
    FontId::new(font(ui).size, FontFamily::Name("bold".into()))
}

pub fn text_width(ui: &Ui, text: &str, f: &FontId) -> f32 {
    ui.fonts_mut(|fo| {
        fo.layout_no_wrap(text.to_string(), f.clone(), TEXT)
            .size()
            .x
    })
}

/// A `QLabel`: left-aligned, vertically centred in `r`.
pub fn label(ui: &Ui, r: Rect, text: &str, colour: Color32) {
    ui.painter().text(
        pos2(r.min.x, r.center().y),
        Align2::LEFT_CENTER,
        text,
        font(ui),
        colour,
    );
}

/// A multi-line `QLabel` from the top of `r`; returns its height.
pub fn note(ui: &Ui, r: Rect, text: &str, colour: Color32) -> f32 {
    let g = ui.fonts_mut(|fo| fo.layout(text.to_string(), font(ui), colour, r.width()));
    let h = g.size().y;
    ui.painter().galley(r.min, g, colour);
    h
}

/// Arrow glyphs of `assets/ui/controls/{up,down}.svg`: a chevron 10 wide in
/// a 16 box, stroke 2.
fn chevron(ui: &Ui, c: egui::Pos2, size: f32, up: bool, colour: Color32) {
    let s = size / 16.0;
    let (y0, y1) = if up { (3.0, -2.0) } else { (-2.5, 2.5) };
    let pts = [
        pos2(c.x - 5.0 * s, c.y + y0 * s),
        pos2(c.x, c.y + y1 * s),
        pos2(c.x + 5.0 * s, c.y + y0 * s),
    ];
    ui.painter()
        .line(pts.to_vec(), Stroke::new(2.0 * s.max(0.75), colour));
}

/// A `QCheckBox`: a 22 px square indicator (#F08000 with a check when on,
/// #425f5d when off; lighter on hover; 1 px #333 border), 6 px, the label.
/// Returns its response (clicked toggles `on`).
pub fn check(ui: &mut Ui, r: Rect, id: Id, on: &mut bool, text: &str) -> Response {
    let f = font(ui);
    let w = 22.0 + 6.0 + text_width(ui, text, &f);
    let hit = Rect::from_min_size(
        pos2(r.min.x, r.center().y - 11.0),
        vec2(w.min(r.width()), 22.0),
    );
    let resp = ui.interact(hit, id, Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let ind = Rect::from_min_size(hit.min, vec2(22.0, 22.0));
    let hover = resp.hovered();
    let fill = match (*on, hover) {
        (true, false) => ORANGE,
        (true, true) => ORANGE_HOVER,
        (false, false) => TEAL,
        (false, true) => TEAL_HOVER,
    };
    let p = ui.painter();
    p.rect_filled(ind, 0.0, fill);
    let border = if hover {
        Color32::from_rgb(0x55, 0x55, 0x55)
    } else {
        Color32::from_rgb(0x33, 0x33, 0x33)
    };
    p.rect_stroke(ind, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);
    if *on {
        // check.svg: M3 8 L6 11 L13 4 in a 16 box, centred in the 22.
        let o = ind.min + vec2(3.0, 3.0);
        let pts = [o + vec2(3.0, 8.0), o + vec2(6.0, 11.0), o + vec2(13.0, 4.0)];
        p.line(pts.to_vec(), Stroke::new(2.0, TEXT));
    }
    p.text(
        pos2(ind.max.x + 6.0, hit.center().y),
        Align2::LEFT_CENTER,
        text,
        f,
        TEXT,
    );
    resp
}

fn field_frame(ui: &Ui, r: Rect, focused: bool, hovered: bool) {
    let p = ui.painter();
    p.rect_filled(r, 0.0, FIELD);
    let border = if focused {
        ORANGE
    } else if hovered {
        Color32::from_rgb(0x77, 0x77, 0x77)
    } else {
        BORDER
    };
    p.rect_stroke(r, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);
}

/// A `QSpinBox`: the number (and suffix) in a #3c3f41 field, padding 5,
/// with 16 px up/down buttons on the right. Typing edits it (clamped when
/// the field loses focus); the buttons and the mouse wheel step it.
pub fn spin(
    ui: &mut Ui,
    r: Rect,
    id: Id,
    v: &mut i64,
    min: i64,
    max: i64,
    step: i64,
    suffix: &str,
) -> Response {
    let buttons = Rect::from_min_max(
        pos2(r.max.x - 17.0, r.min.y + 1.0),
        pos2(r.max.x - 1.0, r.max.y - 1.0),
    );
    let up = Rect::from_min_max(buttons.min, pos2(buttons.max.x, buttons.center().y));
    let down = Rect::from_min_max(pos2(buttons.min.x, buttons.center().y), buttons.max);
    let text_r = Rect::from_min_max(
        pos2(r.min.x + 5.0, r.min.y + 2.0),
        pos2(buttons.min.x - 2.0, r.max.y - 2.0),
    );
    let buf_id = id.with("buf");
    let mut text: String = ui
        .data(|d| d.get_temp::<String>(buf_id))
        .unwrap_or_else(|| format!("{v}{suffix}"));
    let te = egui::TextEdit::singleline(&mut text)
        .id(id.with("edit"))
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .text_color(TEXT)
        .align(Align2::LEFT_CENTER)
        .desired_width(text_r.width());
    let focused_before = ui.memory(|m| m.has_focus(id.with("edit")));
    field_frame(ui, r, focused_before, ui.rect_contains_pointer(r));
    let resp = ui.put(text_r, te);
    if resp.has_focus() {
        let digits: String = text
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == '-')
            .collect();
        if let Ok(n) = digits.parse::<i64>() {
            if (min..=max).contains(&n) {
                *v = n;
            }
        }
        ui.data_mut(|d| d.insert_temp(buf_id, text));
    } else {
        ui.data_mut(|d| d.remove::<String>(buf_id));
        if resp.lost_focus() {
            *v = (*v).clamp(min, max);
        }
    }
    let p = ui.painter();
    for (b, is_up) in [(up, true), (down, false)] {
        let br = ui.interact(b, id.with(is_up), Sense::click());
        p.rect_filled(
            b,
            0.0,
            if br.hovered() {
                Color32::from_rgb(0x5a, 0x5c, 0x5e)
            } else {
                SUB_BUTTON
            },
        );
        chevron(ui, b.center(), 10.0, is_up, TEXT);
        if br.clicked() {
            *v = (*v + if is_up { step } else { -step }).clamp(min, max);
            ui.data_mut(|d| d.remove::<String>(buf_id));
        }
    }
    p.vline(buttons.min.x, buttons.y_range(), Stroke::new(1.0, BORDER));
    if ui.rect_contains_pointer(r) {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            *v = (*v + if scroll > 0.0 { step } else { -step }).clamp(min, max);
        }
    }
    resp
}

/// A `QComboBox`: the current label in a #3c3f41 field with a 20 px
/// drop-down button; a click lists the options (#303234, selection
/// #425f5d). Returns true when the choice changed.
pub fn combo(ui: &mut Ui, r: Rect, id: Id, current: &mut usize, labels: &[&str]) -> bool {
    let resp = ui.interact(r, id, Sense::click());
    field_frame(
        ui,
        r,
        egui::Popup::is_id_open(ui.ctx(), id.with("popup")),
        resp.hovered(),
    );
    let drop = Rect::from_min_max(
        pos2(r.max.x - 21.0, r.min.y + 1.0),
        pos2(r.max.x - 1.0, r.max.y - 1.0),
    );
    let p = ui.painter();
    p.rect_filled(drop, 0.0, SUB_BUTTON);
    p.vline(drop.min.x, drop.y_range(), Stroke::new(1.0, BORDER));
    chevron(ui, drop.center(), 12.0, false, TEXT);
    let shown = labels.get(*current).copied().unwrap_or("");
    let clip = Rect::from_min_max(r.min, pos2(drop.min.x - 2.0, r.max.y));
    ui.painter().with_clip_rect(clip).text(
        pos2(r.min.x + 6.0, r.center().y),
        Align2::LEFT_CENTER,
        shown,
        font(ui),
        TEXT,
    );
    let mut changed = false;
    egui::Popup::menu(&resp)
        .id(id.with("popup"))
        .width(r.width())
        .gap(0.0)
        .frame(
            egui::Frame::NONE
                .fill(POPUP)
                .stroke(Stroke::new(1.0, Color32::from_rgb(0x66, 0x66, 0x66)))
                .inner_margin(2.0),
        )
        .show(|ui| {
            ui.set_min_width(r.width() - 6.0);
            let h = r.height() - 4.0;
            for (i, l) in labels.iter().enumerate() {
                let (row, rr) = ui.allocate_exact_size(vec2(r.width() - 6.0, h), Sense::click());
                let sel =
                    rr.hovered() || (i == *current && !ui.rect_contains_pointer(ui.min_rect()));
                if sel {
                    ui.painter().rect_filled(row, 0.0, TEAL);
                }
                ui.painter().text(
                    pos2(row.min.x + 4.0, row.center().y),
                    Align2::LEFT_CENTER,
                    *l,
                    font(ui),
                    if sel { Color32::WHITE } else { TEXT },
                );
                if rr.clicked() {
                    changed = *current != i;
                    *current = i;
                    ui.close();
                }
            }
        });
    changed
}

/// A horizontal `QSlider` 0..=100: a 4 px #444 groove (#425f5d left of the
/// handle) and a 12 px #ddd handle. Dragging or clicking sets `v`.
pub fn slider(ui: &mut Ui, r: Rect, id: Id, v: &mut i64) -> Response {
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let (x0, x1) = (r.min.x + 6.0, r.max.x - 6.0);
    if let Some(p) = resp.interact_pointer_pos() {
        if resp.dragged() || resp.clicked() {
            *v = (((p.x - x0) / (x1 - x0)).clamp(0.0, 1.0) * 100.0).round() as i64;
        }
    }
    let t = (*v as f32 / 100.0).clamp(0.0, 1.0);
    let hx = x0 + (x1 - x0) * t;
    let cy = r.center().y;
    let groove = Rect::from_min_max(pos2(r.min.x, cy - 3.0), pos2(r.max.x, cy + 3.0));
    let p = ui.painter();
    p.rect_filled(groove, 0.0, SUB_BUTTON);
    p.rect_stroke(groove, 0.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
    p.rect_filled(
        Rect::from_min_max(groove.min + vec2(1.0, 1.0), pos2(hx, groove.max.y - 1.0)),
        0.0,
        TEAL,
    );
    let handle = Rect::from_center_size(pos2(hx, cy), vec2(12.0, 14.0));
    p.rect_filled(handle, 0.0, Color32::from_rgb(0xdd, 0xdd, 0xdd));
    p.rect_stroke(
        handle,
        0.0,
        Stroke::new(1.0, Color32::from_rgb(0x88, 0x88, 0x88)),
        StrokeKind::Inside,
    );
    resp
}

/// A `QPushButton` (#3c3f41, #555 border; the default button's border
/// orange).
pub fn button(ui: &mut Ui, r: Rect, id: Id, text: &str, default: bool) -> Response {
    let resp = ui.interact(r, id, Sense::click());
    let fill = if resp.is_pointer_button_down_on() {
        Color32::from_rgb(0x30, 0x33, 0x34)
    } else if resp.hovered() {
        HOVER
    } else {
        FIELD
    };
    let border = if default {
        ORANGE
    } else if resp.hovered() {
        Color32::from_rgb(0x77, 0x77, 0x77)
    } else {
        BORDER
    };
    let p = ui.painter();
    p.rect_filled(r, 0.0, fill);
    p.rect_stroke(r, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);
    p.text(r.center(), Align2::CENTER_CENTER, text, font(ui), TEXT);
    resp
}

/// The Settings window's "Apply & Restart": #425f5d, white bold, #333
/// border.
pub fn strong_button(ui: &mut Ui, r: Rect, id: Id, text: &str) -> Response {
    let resp = ui.interact(r, id, Sense::click());
    let fill = if resp.is_pointer_button_down_on() {
        Color32::from_rgb(0x3a, 0x52, 0x50)
    } else if resp.hovered() {
        TEAL_HOVER
    } else {
        TEAL
    };
    let p = ui.painter();
    p.rect_filled(r, 0.0, fill);
    let border = if resp.hovered() {
        BORDER
    } else {
        Color32::from_rgb(0x33, 0x33, 0x33)
    };
    p.rect_stroke(r, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);
    p.text(
        r.center(),
        Align2::CENTER_CENTER,
        text,
        bold(ui),
        Color32::WHITE,
    );
    resp
}

/// A `QGroupBox` frame for the box at `r` (its widget rect): a 1 px border
/// from the middle of the bold title down, the title 15 px in.
pub fn group_frame(ui: &Ui, r: Rect, title: &str, border: Color32) {
    let b = bold(ui);
    let th = b.size * 1.2;
    let frame = Rect::from_min_max(pos2(r.min.x, r.min.y + th * 0.5), r.max);
    let p = ui.painter();
    p.rect_stroke(frame, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);
    let tw = text_width(ui, title, &b);
    p.rect_filled(
        Rect::from_min_size(pos2(r.min.x + 10.0, r.min.y), vec2(tw + 10.0, th)),
        0.0,
        WINDOW,
    );
    p.text(
        pos2(r.min.x + 15.0, r.min.y + th * 0.5),
        Align2::LEFT_CENTER,
        title,
        b,
        TEXT,
    );
}

/// Inner margins of a group box's layout: from its widget rect to its
/// contents (title row above).
pub const GROUP_LEFT: f32 = 17.0;
pub const GROUP_TOP: f32 = 27.0;
pub const GROUP_BOTTOM: f32 = 17.0;

/// A `QTabBar` (the Settings window's: #3c3f41 tabs, #ccc text, padding
/// 5 10, the current one #F08000 with white text). Returns the bar's height.
pub fn tab_bar(ui: &mut Ui, at: egui::Pos2, id: Id, titles: &[&str], current: &mut usize) -> f32 {
    let f = font(ui);
    let h = (f.size * 1.35 + 10.0).round();
    let mut x = at.x;
    for (i, t) in titles.iter().enumerate() {
        let w = text_width(ui, t, &f) + 20.0;
        let r = Rect::from_min_size(pos2(x, at.y), vec2(w, h));
        let resp = ui.interact(r, id.with(i), Sense::click());
        if resp.clicked() {
            *current = i;
        }
        let (fill, fg) = if i == *current {
            (ORANGE, Color32::WHITE)
        } else if resp.hovered() {
            (HOVER, DIM_TEXT)
        } else {
            (FIELD, DIM_TEXT)
        };
        let p = ui.painter();
        p.rect_filled(r, 0.0, fill);
        p.rect_stroke(r, 0.0, Stroke::new(1.0, BORDER), StrokeKind::Inside);
        p.text(r.center(), Align2::CENTER_CENTER, *t, f.clone(), fg);
        x += w - 1.0;
    }
    h
}

/// Rows top to bottom inside `x0..x1`, `spacing` apart (a `QVBoxLayout`).
pub struct Rows {
    pub x0: f32,
    pub x1: f32,
    pub y: f32,
    pub spacing: f32,
}

impl Rows {
    pub fn new(r: Rect, spacing: f32) -> Rows {
        Rows {
            x0: r.min.x,
            x1: r.max.x,
            y: r.min.y,
            spacing,
        }
    }
    pub fn row(&mut self, h: f32) -> Rect {
        let r = Rect::from_min_max(pos2(self.x0, self.y), pos2(self.x1, self.y + h));
        self.y += h + self.spacing;
        r
    }
}

/// Split `r` into columns of the given widths (`None` stretches; stretches
/// share what is left equally), `gap` apart (a `QHBoxLayout`).
pub fn columns(r: Rect, widths: &[Option<f32>], gap: f32) -> Vec<Rect> {
    let fixed: f32 = widths.iter().flatten().sum();
    let n_stretch = widths.iter().filter(|w| w.is_none()).count().max(1) as f32;
    let free =
        (r.width() - fixed - gap * (widths.len().saturating_sub(1)) as f32).max(0.0) / n_stretch;
    let mut x = r.min.x;
    widths
        .iter()
        .map(|w| {
            let w = w.unwrap_or(free);
            let c = Rect::from_min_max(pos2(x, r.min.y), pos2(x + w, r.max.y));
            x += w + gap;
            c
        })
        .collect()
}

/// `TwoColumns`: the two halves of `r`, 6 px apart.
pub fn halves(r: Rect) -> [Rect; 2] {
    let c = columns(r, &[None, None], 6.0);
    [c[0], c[1]]
}

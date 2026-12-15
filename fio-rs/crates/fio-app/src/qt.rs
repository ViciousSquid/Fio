//! Widgets drawn as the Python editor's Qt controls look under its
//! stylesheets (`editor_styles.CONTROL_STYLESHEET`, `main.dark_stylesheet`,
//! and a dialog's own sheet such as `SettingsWindow._apply_stylesheet`), for
//! ports of its dialogs. Every widget takes the rect Qt's layout would give
//! it, so a dialog is laid out as its Python `QLayout`s are.

use egui::{
    pos2, vec2, Align2, Color32, FontFamily, FontId, Id, Rect, Response, Sense, Stroke, StrokeKind,
    Ui,
};

/// The colours, corners and border policy every widget here draws with.
/// `CLASSIC` is the Python editor's stylesheets exactly; `clean` is the
/// alternative look (fills instead of outlines, rounded corners, one
/// accent).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    pub clean: bool,
    /// Behind the panels (Clean: the gaps between them).
    pub backdrop: Color32,
    pub window: Color32,
    /// A group's card (Clean only; Classic draws a frame instead).
    pub card: Color32,
    pub field: Color32,
    pub field_hover: Color32,
    pub field_down: Color32,
    pub border: Color32,
    pub border_hover: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub note: Color32,
    pub accent: Color32,
    pub accent_hover: Color32,
    /// A check box when off.
    pub off: Color32,
    pub off_hover: Color32,
    pub off_border: Color32,
    pub sub_button: Color32,
    pub sub_button_hover: Color32,
    pub popup: Color32,
    pub popup_border: Color32,
    /// The highlighted row of a list (Classic: #425f5d).
    pub select: Color32,
    pub strong: Color32,
    pub strong_hover: Color32,
    pub r_panel: f32,
    pub r_field: f32,
    pub r_check: f32,
}

pub const CLASSIC: Palette = Palette {
    clean: false,
    backdrop: Color32::from_rgb(0x2b, 0x2b, 0x2b),
    window: Color32::from_rgb(0x2b, 0x2b, 0x2b),
    card: Color32::from_rgb(0x2b, 0x2b, 0x2b),
    field: Color32::from_rgb(0x3c, 0x3f, 0x41),
    field_hover: Color32::from_rgb(0x4b, 0x4d, 0x4d),
    field_down: Color32::from_rgb(0x30, 0x33, 0x34),
    border: Color32::from_rgb(0x55, 0x55, 0x55),
    border_hover: Color32::from_rgb(0x77, 0x77, 0x77),
    text: Color32::from_rgb(0xe0, 0xe0, 0xe0),
    dim: Color32::from_rgb(0xcc, 0xcc, 0xcc),
    note: Color32::from_rgb(0x9f, 0xb7, 0xb5),
    accent: Color32::from_rgb(0xF0, 0x80, 0x00),
    accent_hover: Color32::from_rgb(0xFF, 0x8C, 0x00),
    off: Color32::from_rgb(0x42, 0x5f, 0x5d),
    off_hover: Color32::from_rgb(0x4a, 0x6b, 0x73),
    off_border: Color32::from_rgb(0x33, 0x33, 0x33),
    sub_button: Color32::from_rgb(0x44, 0x44, 0x44),
    sub_button_hover: Color32::from_rgb(0x5a, 0x5c, 0x5e),
    popup: Color32::from_rgb(0x30, 0x32, 0x34),
    popup_border: Color32::from_rgb(0x66, 0x66, 0x66),
    select: Color32::from_rgb(0x42, 0x5f, 0x5d),
    strong: Color32::from_rgb(0x42, 0x5f, 0x5d),
    strong_hover: Color32::from_rgb(0x4a, 0x6b, 0x73),
    r_panel: 0.0,
    r_field: 0.0,
    r_check: 0.0,
};

/// The Clean look with `accent` (and its hover) as its one accent colour.
pub const fn clean(accent: Color32, accent_hover: Color32, select: Color32) -> Palette {
    Palette {
        clean: true,
        backdrop: Color32::from_rgb(0x11, 0x15, 0x1c),
        window: Color32::from_rgb(0x1b, 0x21, 0x2b),
        card: Color32::from_rgb(0x22, 0x29, 0x35),
        field: Color32::from_rgb(0x2c, 0x34, 0x43),
        field_hover: Color32::from_rgb(0x35, 0x3e, 0x4f),
        field_down: Color32::from_rgb(0x26, 0x2d, 0x3a),
        border: Color32::TRANSPARENT,
        border_hover: Color32::from_rgb(0x46, 0x50, 0x62),
        text: Color32::from_rgb(0xe6, 0xe9, 0xef),
        dim: Color32::from_rgb(0xa9, 0xb2, 0xc1),
        note: Color32::from_rgb(0x8a, 0x98, 0xab),
        accent,
        accent_hover,
        off: Color32::from_rgb(0x2c, 0x34, 0x43),
        off_hover: Color32::from_rgb(0x35, 0x3e, 0x4f),
        off_border: Color32::from_rgb(0x46, 0x50, 0x62),
        sub_button: Color32::TRANSPARENT,
        sub_button_hover: Color32::from_rgb(0x3a, 0x44, 0x56),
        popup: Color32::from_rgb(0x22, 0x29, 0x35),
        popup_border: Color32::from_rgb(0x3a, 0x44, 0x56),
        select,
        strong: Color32::from_rgb(0x2c, 0x34, 0x43),
        strong_hover: Color32::from_rgb(0x35, 0x3e, 0x4f),
        r_panel: 10.0,
        r_field: 6.0,
        r_check: 4.0,
    }
}

pub const CLEAN_BLUE: Palette = clean(Color32::from_rgb(0x3b, 0x7d, 0xd8), Color32::from_rgb(0x4d, 0x8d, 0xe6), Color32::from_rgb(0x2b, 0x4a, 0x73));
pub const CLEAN_ORANGE: Palette = clean(Color32::from_rgb(0xE8, 0x7A, 0x00), Color32::from_rgb(0xF5, 0x8B, 0x1a), Color32::from_rgb(0x5a, 0x3c, 0x1a));

static LOOK: std::sync::RwLock<Palette> = std::sync::RwLock::new(CLASSIC);

/// The palette in use.
pub fn p() -> Palette {
    *LOOK.read().unwrap()
}

/// Use `palette` from now on, for these widgets and egui's own.
pub fn set_look(ctx: &egui::Context, palette: Palette) {
    *LOOK.write().unwrap() = palette;
    if !palette.clean {
        return;
    }
    let q = palette;
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        v.panel_fill = q.window;
        v.window_fill = q.window;
        v.faint_bg_color = q.card;
        v.extreme_bg_color = q.field;
        v.window_stroke = Stroke::new(1.0, q.popup_border);
        v.window_corner_radius = egui::CornerRadius::same(q.r_panel as u8);
        v.menu_corner_radius = egui::CornerRadius::same(8);
        v.window_shadow = egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(110) };
        v.popup_shadow = egui::Shadow { offset: [0, 6], blur: 16, spread: 0, color: Color32::from_black_alpha(90) };
        v.selection.bg_fill = q.accent;
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        v.hyperlink_color = q.accent_hover;
        let r = egui::CornerRadius::same(q.r_field as u8);
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = q.window;
        w.noninteractive.weak_bg_fill = q.window;
        w.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_white_alpha(14));
        w.noninteractive.fg_stroke = Stroke::new(1.0, q.dim);
        w.noninteractive.corner_radius = r;
        for (st, fill) in [(&mut w.inactive, q.field), (&mut w.hovered, q.field_hover), (&mut w.active, q.field_down), (&mut w.open, q.field_hover)] {
            st.bg_fill = fill;
            st.weak_bg_fill = fill;
            st.bg_stroke = Stroke::NONE;
            st.corner_radius = r;
            st.expansion = 0.0;
        }
        w.inactive.fg_stroke = Stroke::new(1.0, q.text);
        w.hovered.fg_stroke = Stroke::new(1.5, Color32::WHITE);
        w.active.fg_stroke = Stroke::new(1.5, Color32::WHITE);
        w.open.fg_stroke = Stroke::new(1.0, q.text);
        v.override_text_color = Some(q.text);
        let sp = &mut s.spacing;
        sp.item_spacing = vec2(8.0, 6.0);
        sp.button_padding = vec2(10.0, 5.0);
        sp.interact_size.y = 28.0;
        sp.menu_margin = egui::Margin::same(6);
        sp.window_margin = egui::Margin::same(12);
    });
}

/// A panel's frame in the Clean look: a rounded card with 6 px of backdrop
/// around it (`None` in Classic: egui's own).
pub fn panel_frame() -> Option<egui::Frame> {
    let q = p();
    q.clean.then(|| {
        egui::Frame::NONE
            .fill(q.window)
            .corner_radius(q.r_panel)
            .inner_margin(egui::Margin::same(10))
            .outer_margin(egui::Margin::same(3))
    })
}

/// A view's image (the 3D or a 2D view's texture) in `rect`, its corners
/// rounded by `radius` (Clean; 0 in Classic).
pub fn paint_view(painter: &egui::Painter, tex: egui::TextureId, rect: Rect, radius: egui::CornerRadius) {
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(tex, uv));
}

/// A label over a view ("3D", "Top (XZ) grid 16"): Clean puts it on a
/// translucent rounded chip.
pub fn view_label(painter: &egui::Painter, at: egui::Pos2, text: &str, f: FontId, colour: Color32) {
    if p().clean {
        let g = painter.layout_no_wrap(text.to_string(), f, Color32::WHITE);
        let chip = Rect::from_min_size(at - vec2(2.0, 0.0), g.size() + vec2(16.0, 8.0));
        painter.rect_filled(chip, 6.0, Color32::from_black_alpha(130));
        painter.galley(chip.min + vec2(8.0, 4.0), g, Color32::WHITE);
    } else {
        painter.text(at, Align2::LEFT_TOP, text, f, colour);
    }
}

/// A bar's frame (menu, toolbar, status) in the Clean look: on the
/// backdrop, no border.
pub fn bar_frame() -> Option<egui::Frame> {
    let q = p();
    q.clean.then(|| egui::Frame::NONE.fill(q.backdrop).inner_margin(egui::Margin::symmetric(10, 5)))
}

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
        fo.layout_no_wrap(text.to_string(), f.clone(), p().text)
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
    let q = p();
    let f = font(ui);
    let w = 22.0 + 6.0 + text_width(ui, text, &f);
    let hit = Rect::from_min_size(pos2(r.min.x, r.center().y - 11.0), vec2(w.min(r.width()), 22.0));
    let resp = ui.interact(hit, id, Sense::click());
    if resp.clicked() {
        *on = !*on;
    }
    let ind = Rect::from_min_size(hit.min, vec2(22.0, 22.0));
    let hover = resp.hovered();
    let fill = match (*on, hover) {
        (true, false) => q.accent,
        (true, true) => q.accent_hover,
        (false, false) => q.off,
        (false, true) => q.off_hover,
    };
    let painter = ui.painter();
    painter.rect_filled(ind, q.r_check, fill);
    if !q.clean || !*on {
        let border = if hover && !q.clean { q.border } else { q.off_border };
        painter.rect_stroke(ind, q.r_check, Stroke::new(1.0, border), StrokeKind::Inside);
    }
    if *on {
        // check.svg: M3 8 L6 11 L13 4 in a 16 box, centred in the 22.
        let o = ind.min + vec2(3.0, 3.0);
        let pts = [o + vec2(3.0, 8.0), o + vec2(6.0, 11.0), o + vec2(13.0, 4.0)];
        painter.line(pts.to_vec(), Stroke::new(2.0, if q.clean { Color32::WHITE } else { q.text }));
    }
    painter.text(pos2(ind.max.x + 6.0 + if q.clean { 2.0 } else { 0.0 }, hit.center().y), Align2::LEFT_CENTER, text, f, q.text);
    resp
}

fn field_frame(ui: &Ui, r: Rect, focused: bool, hovered: bool) {
    let q = p();
    let painter = ui.painter();
    painter.rect_filled(r, q.r_field, if q.clean && hovered { q.field_hover } else { q.field });
    let border = if focused {
        q.accent
    } else if hovered {
        q.border_hover
    } else {
        q.border
    };
    if !(q.clean && !focused) {
        painter.rect_stroke(r, q.r_field, Stroke::new(1.0, border), StrokeKind::Inside);
    }
}

/// A `QSpinBox`: the number (and suffix) in a #3c3f41 field, padding 5,
/// with 16 px up/down buttons on the right. Typing edits it (clamped when
/// the field loses focus); the buttons and the mouse wheel step it.
#[allow(clippy::too_many_arguments)]
pub fn spin(ui: &mut Ui, r: Rect, id: Id, v: &mut i64, min: i64, max: i64, step: i64, suffix: &str) -> Response {
    let q = p();
    let pad = if q.clean { 10.0 } else { 5.0 };
    let buttons = Rect::from_min_max(pos2(r.max.x - 17.0 - if q.clean { 4.0 } else { 0.0 }, r.min.y + 1.0), pos2(r.max.x - 1.0 - if q.clean { 4.0 } else { 0.0 }, r.max.y - 1.0));
    let up = Rect::from_min_max(buttons.min, pos2(buttons.max.x, buttons.center().y));
    let down = Rect::from_min_max(pos2(buttons.min.x, buttons.center().y), buttons.max);
    let text_r = Rect::from_min_max(pos2(r.min.x + pad, r.min.y + 2.0), pos2(buttons.min.x - 2.0, r.max.y - 2.0));
    let buf_id = id.with("buf");
    let mut text: String = ui.data(|d| d.get_temp::<String>(buf_id)).unwrap_or_else(|| format!("{v}{suffix}"));
    let te = egui::TextEdit::singleline(&mut text)
        .id(id.with("edit"))
        .frame(egui::Frame::NONE)
        .margin(egui::Margin::ZERO)
        .text_color(q.text)
        .align(Align2::LEFT_CENTER)
        .desired_width(text_r.width());
    let focused_before = ui.memory(|m| m.has_focus(id.with("edit")));
    field_frame(ui, r, focused_before, ui.rect_contains_pointer(r));
    let resp = ui.put(text_r, te);
    if resp.has_focus() {
        let digits: String = text.chars().filter(|c| c.is_ascii_digit() || *c == '-').collect();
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
    let painter = ui.painter();
    for (b, is_up) in [(up, true), (down, false)] {
        let br = ui.interact(b, id.with(is_up), Sense::click());
        let fill = if br.hovered() { q.sub_button_hover } else { q.sub_button };
        painter.rect_filled(b, if q.clean { 3.0 } else { 0.0 }, fill);
        chevron(ui, b.center(), 10.0, is_up, if q.clean { q.dim } else { q.text });
        if br.clicked() {
            *v = (*v + if is_up { step } else { -step }).clamp(min, max);
            ui.data_mut(|d| d.remove::<String>(buf_id));
        }
    }
    if !q.clean {
        painter.vline(buttons.min.x, buttons.y_range(), Stroke::new(1.0, q.border));
    }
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
    let q = p();
    let resp = ui.interact(r, id, Sense::click());
    field_frame(ui, r, egui::Popup::is_id_open(ui.ctx(), id.with("popup")), resp.hovered());
    let drop = Rect::from_min_max(pos2(r.max.x - 21.0, r.min.y + 1.0), pos2(r.max.x - 1.0, r.max.y - 1.0));
    let painter = ui.painter();
    if !q.clean {
        painter.rect_filled(drop, 0.0, q.sub_button);
        painter.vline(drop.min.x, drop.y_range(), Stroke::new(1.0, q.border));
    }
    chevron(ui, drop.center() - vec2(if q.clean { 4.0 } else { 0.0 }, 0.0), 12.0, false, if q.clean { q.dim } else { q.text });
    let shown = labels.get(*current).copied().unwrap_or("");
    let clip = Rect::from_min_max(r.min, pos2(drop.min.x - 2.0, r.max.y));
    ui.painter().with_clip_rect(clip).text(pos2(r.min.x + if q.clean { 10.0 } else { 6.0 }, r.center().y), Align2::LEFT_CENTER, shown, font(ui), q.text);
    let mut changed = false;
    egui::Popup::menu(&resp)
        .id(id.with("popup"))
        .width(r.width())
        .gap(if q.clean { 4.0 } else { 0.0 })
        .frame(egui::Frame::NONE.fill(q.popup).stroke(Stroke::new(1.0, q.popup_border)).corner_radius(q.r_field).inner_margin(if q.clean { 4.0 } else { 2.0 }))
        .show(|ui| {
            ui.set_min_width(r.width() - 6.0);
            let h = r.height() - 4.0;
            for (i, l) in labels.iter().enumerate() {
                let (row, rr) = ui.allocate_exact_size(vec2(r.width() - 6.0, h), Sense::click());
                let sel = rr.hovered() || (i == *current && !ui.rect_contains_pointer(ui.min_rect()));
                if sel {
                    ui.painter().rect_filled(row, q.r_check, q.select);
                }
                ui.painter().text(pos2(row.min.x + if q.clean { 8.0 } else { 4.0 }, row.center().y), Align2::LEFT_CENTER, *l, font(ui), if sel { Color32::WHITE } else { q.text });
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
    let q = p();
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let (x0, x1) = (r.min.x + 6.0, r.max.x - 6.0);
    if let Some(pp) = resp.interact_pointer_pos() {
        if resp.dragged() || resp.clicked() {
            *v = (((pp.x - x0) / (x1 - x0)).clamp(0.0, 1.0) * 100.0).round() as i64;
        }
    }
    let t = (*v as f32 / 100.0).clamp(0.0, 1.0);
    let hx = x0 + (x1 - x0) * t;
    let cy = r.center().y;
    let painter = ui.painter();
    if q.clean {
        let groove = Rect::from_min_max(pos2(r.min.x, cy - 2.0), pos2(r.max.x, cy + 2.0));
        painter.rect_filled(groove, 2.0, q.field);
        painter.rect_filled(Rect::from_min_max(groove.min, pos2(hx, groove.max.y)), 2.0, q.accent);
        let hr = if resp.hovered() || resp.dragged() { 8.0 } else { 7.0 };
        painter.circle_filled(pos2(hx, cy), hr, Color32::WHITE);
        return resp;
    }
    let groove = Rect::from_min_max(pos2(r.min.x, cy - 3.0), pos2(r.max.x, cy + 3.0));
    painter.rect_filled(groove, 0.0, q.sub_button);
    painter.rect_stroke(groove, 0.0, Stroke::new(1.0, q.border), StrokeKind::Inside);
    painter.rect_filled(Rect::from_min_max(groove.min + vec2(1.0, 1.0), pos2(hx, groove.max.y - 1.0)), 0.0, q.select);
    let handle = Rect::from_center_size(pos2(hx, cy), vec2(12.0, 14.0));
    painter.rect_filled(handle, 0.0, Color32::from_rgb(0xdd, 0xdd, 0xdd));
    painter.rect_stroke(handle, 0.0, Stroke::new(1.0, Color32::from_rgb(0x88, 0x88, 0x88)), StrokeKind::Inside);
    resp
}

/// A `QPushButton` (#3c3f41, #555 border; the default button's border
/// orange). Clean: the default button is filled with the accent.
pub fn button(ui: &mut Ui, r: Rect, id: Id, text: &str, default: bool) -> Response {
    let q = p();
    let resp = ui.interact(r, id, Sense::click());
    let down = resp.is_pointer_button_down_on();
    let painter = ui.painter();
    if q.clean {
        let fill = match (default, down, resp.hovered()) {
            (true, _, true) => q.accent_hover,
            (true, _, _) => q.accent,
            (false, true, _) => q.field_down,
            (false, _, true) => q.field_hover,
            _ => q.field,
        };
        painter.rect_filled(r, q.r_field, fill);
        let f = if default { bold(ui) } else { font(ui) };
        painter.text(r.center(), Align2::CENTER_CENTER, text, f, if default { Color32::WHITE } else { q.text });
        return resp;
    }
    let fill = if down {
        q.field_down
    } else if resp.hovered() {
        q.field_hover
    } else {
        q.field
    };
    let border = if default {
        q.accent
    } else if resp.hovered() {
        q.border_hover
    } else {
        q.border
    };
    painter.rect_filled(r, 0.0, fill);
    painter.rect_stroke(r, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);
    painter.text(r.center(), Align2::CENTER_CENTER, text, font(ui), q.text);
    resp
}

/// The Settings window's "Apply & Restart": #425f5d, white bold, #333
/// border. Clean: a plain field-coloured button, bold.
pub fn strong_button(ui: &mut Ui, r: Rect, id: Id, text: &str) -> Response {
    let q = p();
    let resp = ui.interact(r, id, Sense::click());
    let fill = if resp.is_pointer_button_down_on() {
        if q.clean { q.field_down } else { Color32::from_rgb(0x3a, 0x52, 0x50) }
    } else if resp.hovered() {
        q.strong_hover
    } else {
        q.strong
    };
    let painter = ui.painter();
    painter.rect_filled(r, q.r_field, fill);
    if !q.clean {
        let border = if resp.hovered() { q.border } else { Color32::from_rgb(0x33, 0x33, 0x33) };
        painter.rect_stroke(r, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);
    }
    painter.text(r.center(), Align2::CENTER_CENTER, text, bold(ui), Color32::WHITE);
    resp
}

/// A `QGroupBox` frame for the box at `r` (its widget rect): a 1 px border
/// from the middle of the bold title down, the title 15 px in. Clean: a
/// rounded card with the title inside it; `border` other than the
/// palette's (the Cache group's red) becomes a thin outline.
pub fn group_frame(ui: &Ui, r: Rect, title: &str, border: Color32) {
    let q = p();
    let b = bold(ui);
    let th = b.size * 1.2;
    let painter = ui.painter();
    if q.clean {
        let card = Rect::from_min_max(pos2(r.min.x, r.min.y + 2.0), r.max);
        painter.rect_filled(card, q.r_panel, q.card);
        if border != q.border && border != CLASSIC.border {
            painter.rect_stroke(card, q.r_panel, Stroke::new(1.0, border.gamma_multiply(0.7)), StrokeKind::Inside);
        }
        painter.text(pos2(r.min.x + 15.0, r.min.y + th * 0.5 + 6.0), Align2::LEFT_CENTER, title, b, q.text);
        return;
    }
    let frame = Rect::from_min_max(pos2(r.min.x, r.min.y + th * 0.5), r.max);
    painter.rect_stroke(frame, 0.0, Stroke::new(1.0, border), StrokeKind::Inside);
    let tw = text_width(ui, title, &b);
    painter.rect_filled(Rect::from_min_size(pos2(r.min.x + 10.0, r.min.y), vec2(tw + 10.0, th)), 0.0, q.window);
    painter.text(pos2(r.min.x + 15.0, r.min.y + th * 0.5), Align2::LEFT_CENTER, title, b, q.text);
}

/// Inner margins of a group box's layout: from its widget rect to its
/// contents (title row above).
pub const GROUP_LEFT: f32 = 17.0;
pub const GROUP_TOP: f32 = 27.0;
pub const GROUP_BOTTOM: f32 = 17.0;

/// A `QTabBar` (the Settings window's: #3c3f41 tabs, #ccc text, padding
/// 5 10, the current one #F08000 with white text). Clean: rounded tabs
/// 6 px apart, no borders. Returns the bar's height.
pub fn tab_bar(ui: &mut Ui, at: egui::Pos2, id: Id, titles: &[&str], current: &mut usize) -> f32 {
    let q = p();
    let f = font(ui);
    let h = (f.size * 1.35 + 10.0).round();
    let mut x = at.x;
    for (i, t) in titles.iter().enumerate() {
        let w = text_width(ui, t, &f) + if q.clean { 24.0 } else { 20.0 };
        let r = Rect::from_min_size(pos2(x, at.y), vec2(w, h));
        let resp = ui.interact(r, id.with(i), Sense::click());
        if resp.clicked() {
            *current = i;
        }
        let (fill, fg) = if i == *current {
            (q.accent, Color32::WHITE)
        } else if resp.hovered() {
            (q.field_hover, q.dim)
        } else {
            (q.field, q.dim)
        };
        let painter = ui.painter();
        painter.rect_filled(r, q.r_field, fill);
        if !q.clean {
            painter.rect_stroke(r, 0.0, Stroke::new(1.0, q.border), StrokeKind::Inside);
        }
        let tf = if q.clean && i == *current { bold(ui) } else { f.clone() };
        painter.text(r.center(), Align2::CENTER_CENTER, *t, tf, fg);
        x += if q.clean { w + 6.0 } else { w - 1.0 };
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

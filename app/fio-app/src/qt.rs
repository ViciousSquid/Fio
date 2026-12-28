//! The editor's widgets, laid out as the Python editor's Qt controls are
//! (every widget takes the rect Qt's layout would give it, so a ported
//! dialog keeps its Python `QLayout`s) and drawn in the native editor's one
//! look: fills instead of outlines, square corners, one accent (Fio's
//! orange). The look is the same on every platform.

use egui::{
    pos2, vec2, Align2, Color32, FontFamily, FontId, Id, Rect, Response, Sense, Stroke, StrokeKind,
    Ui,
};

/// The colours every widget here draws with: one table, so a colour is
/// changed in one place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Palette {
    /// Behind the panels (the gaps between them).
    pub backdrop: Color32,
    pub window: Color32,
    /// A group's card.
    pub card: Color32,
    pub field: Color32,
    pub field_hover: Color32,
    pub field_down: Color32,
    /// Fields and panels have none (transparent); kept for callers that
    /// compare against it.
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
    /// The highlighted row of a list.
    pub select: Color32,
    pub strong: Color32,
    pub strong_hover: Color32,
}

/// The editor's palette.
pub const PALETTE: Palette = Palette {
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
    accent: Color32::from_rgb(0xE8, 0x7A, 0x00),
    accent_hover: Color32::from_rgb(0xF5, 0x8B, 0x1a),
    off: Color32::from_rgb(0x2c, 0x34, 0x43),
    off_hover: Color32::from_rgb(0x35, 0x3e, 0x4f),
    off_border: Color32::from_rgb(0x46, 0x50, 0x62),
    sub_button: Color32::TRANSPARENT,
    sub_button_hover: Color32::from_rgb(0x3a, 0x44, 0x56),
    popup: Color32::from_rgb(0x22, 0x29, 0x35),
    popup_border: Color32::from_rgb(0x3a, 0x44, 0x56),
    select: Color32::from_rgb(0x5a, 0x3c, 0x1a),
    strong: Color32::from_rgb(0x2c, 0x34, 0x43),
    strong_hover: Color32::from_rgb(0x35, 0x3e, 0x4f),
};

/// The palette in use.
pub const fn p() -> Palette {
    PALETTE
}

/// Style egui's own widgets (menus, windows, text edits) to match.
pub fn apply_style(ctx: &egui::Context) {
    let q = PALETTE;
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        v.panel_fill = q.window;
        v.window_fill = q.window;
        v.faint_bg_color = q.card;
        v.extreme_bg_color = q.field;
        v.window_stroke = Stroke::new(1.0, q.popup_border);
        v.window_corner_radius = egui::CornerRadius::ZERO;
        v.menu_corner_radius = egui::CornerRadius::ZERO;
        v.window_shadow = egui::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: Color32::from_black_alpha(110),
        };
        v.popup_shadow = egui::Shadow {
            offset: [0, 6],
            blur: 16,
            spread: 0,
            color: Color32::from_black_alpha(90),
        };
        v.selection.bg_fill = q.accent;
        v.selection.stroke = Stroke::new(1.0, Color32::WHITE);
        v.hyperlink_color = q.accent_hover;
        let r = egui::CornerRadius::ZERO;
        let w = &mut v.widgets;
        w.noninteractive.bg_fill = q.window;
        w.noninteractive.weak_bg_fill = q.window;
        w.noninteractive.bg_stroke = Stroke::new(1.0, Color32::from_white_alpha(14));
        w.noninteractive.fg_stroke = Stroke::new(1.0, q.dim);
        w.noninteractive.corner_radius = r;
        for (st, fill) in [
            (&mut w.inactive, q.field),
            (&mut w.hovered, q.field_hover),
            (&mut w.active, q.field_down),
            (&mut w.open, q.field_hover),
        ] {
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

/// A view's image (the 3D or a 2D view's texture) in `rect`.
pub fn paint_view(painter: &egui::Painter, tex: egui::TextureId, rect: Rect) {
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    painter.image(tex, rect, uv, Color32::WHITE);
}

/// A label over a view ("Top (XZ) grid 16") on a translucent chip.
pub fn view_label(painter: &egui::Painter, at: egui::Pos2, text: &str, f: FontId) {
    let g = painter.layout_no_wrap(text.to_string(), f, Color32::WHITE);
    let chip = Rect::from_min_size(at - vec2(2.0, 0.0), g.size() + vec2(16.0, 8.0));
    painter.rect_filled(chip, 0.0, Color32::from_black_alpha(130));
    painter.galley(chip.min + vec2(8.0, 4.0), g, Color32::WHITE);
}

/// A bar's frame (menu, toolbar, status): on the backdrop, no border.
pub fn bar_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(PALETTE.backdrop)
        .inner_margin(egui::Margin::symmetric(10, 5))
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
    // The console's "Fio Mono" (IBM Plex Mono) is egui's monospace.
    if let Some(mono) = read("FioMono-Regular.ttf") {
        defs.font_data.insert(
            "Fio Mono".into(),
            std::sync::Arc::new(egui::FontData::from_owned(mono)),
        );
        defs.families
            .get_mut(&FontFamily::Monospace)
            .unwrap()
            .insert(0, "Fio Mono".into());
        // Its arrows and marks stand in where Fio UI has none.
        for f in [FontFamily::Proportional, FontFamily::Name("bold".into())] {
            defs.families.get_mut(&f).unwrap().push("Fio Mono".into());
        }
    }
    // ... and its bold, for the console's links, file names and typed lines.
    let mut mono_bold = defs.families[&FontFamily::Monospace].clone();
    if let Some(bold) = read("FioMono-Bold.ttf") {
        defs.font_data.insert(
            "Fio Mono Bold".into(),
            std::sync::Arc::new(egui::FontData::from_owned(bold)),
        );
        mono_bold.insert(0, "Fio Mono Bold".into());
    }
    defs.families
        .insert(FontFamily::Name("mono-bold".into()), mono_bold);
    // The terminals' font, which Multiplayer's menu has: for what is said to
    // the dead and to who watches.
    let mut terminal = defs.families[&FontFamily::Proportional].clone();
    if let Ok(vt) = std::fs::read(root.join("assets/fonts/VT323-Regular.ttf")) {
        let vt = std::sync::Arc::new(egui::FontData::from_owned(vt));
        defs.font_data.insert("VT323".into(), vt);
        terminal.insert(0, "VT323".into());
    }
    defs.families.insert(FontFamily::Name("terminal".into()), terminal);
    // The Play HUD's fonts (`_HUD_FONT_FILES`), as families "hud1".."hud4"
    // falling back on the proportional ones for what they lack (the ammo's
    // infinity sign), as Qt falls back.
    let fallback = defs.families[&FontFamily::Proportional].clone();
    for (style, file) in crate::hud_text::HUD_FONT_FILES {
        let mut family = Vec::new();
        if let Ok(bytes) = std::fs::read(root.join("assets/fonts").join(file)) {
            let name = format!("HUD {file}");
            defs.font_data.insert(
                name.clone(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            family.push(name);
        }
        family.extend(fallback.iter().cloned());
        defs.families
            .insert(FontFamily::Name(format!("hud{style}").into()), family);
    }
    crate::hud_text::load_units(root);
    ctx.set_fonts(defs);
    set_font_size(ctx, points);
}

/// The editor's text at `points` (`[Display] font_size`).
pub fn set_font_size(ctx: &egui::Context, points: f32) {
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
pub fn chevron(ui: &Ui, c: egui::Pos2, size: f32, up: bool, colour: Color32) {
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

/// A `QCheckBox`: a 22 px square indicator (accent with a white check when
/// on; a field with a thin outline when off; lighter on hover), the label.
/// Returns its response (clicked toggles `on`).
pub fn check(ui: &mut Ui, r: Rect, id: Id, on: &mut bool, text: &str) -> Response {
    let q = p();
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
        (true, false) => q.accent,
        (true, true) => q.accent_hover,
        (false, false) => q.off,
        (false, true) => q.off_hover,
    };
    let painter = ui.painter();
    painter.rect_filled(ind, 0.0, fill);
    if !*on {
        painter.rect_stroke(ind, 0.0, Stroke::new(1.0, q.off_border), StrokeKind::Inside);
    }
    if *on {
        // check.svg: M3 8 L6 11 L13 4 in a 16 box, centred in the 22.
        let o = ind.min + vec2(3.0, 3.0);
        let pts = [o + vec2(3.0, 8.0), o + vec2(6.0, 11.0), o + vec2(13.0, 4.0)];
        painter.line(pts.to_vec(), Stroke::new(2.0, Color32::WHITE));
    }
    painter.text(
        pos2(ind.max.x + 8.0, hit.center().y),
        Align2::LEFT_CENTER,
        text,
        f,
        q.text,
    );
    resp
}

fn field_frame(ui: &Ui, r: Rect, focused: bool, hovered: bool) {
    let q = p();
    let painter = ui.painter();
    painter.rect_filled(r, 0.0, if hovered { q.field_hover } else { q.field });
    if focused {
        painter.rect_stroke(r, 0.0, Stroke::new(1.0, q.accent), StrokeKind::Inside);
    }
}

/// A `QSpinBox`: the number (and suffix) in a field, padding 10, with
/// 16 px up/down buttons on the right. Typing edits it (clamped when
/// the field loses focus); the buttons and the mouse wheel step it.
#[allow(clippy::too_many_arguments)]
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
    let q = p();
    let pad = 10.0;
    let buttons = Rect::from_min_max(
        pos2(r.max.x - 21.0, r.min.y + 1.0),
        pos2(r.max.x - 5.0, r.max.y - 1.0),
    );
    let up = Rect::from_min_max(buttons.min, pos2(buttons.max.x, buttons.center().y));
    let down = Rect::from_min_max(pos2(buttons.min.x, buttons.center().y), buttons.max);
    let text_r = Rect::from_min_max(
        pos2(r.min.x + pad, r.min.y + 2.0),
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
        .text_color(q.text)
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
    let painter = ui.painter();
    for (b, is_up) in [(up, true), (down, false)] {
        let br = ui.interact(b, id.with(is_up), Sense::click());
        let fill = if br.hovered() {
            q.sub_button_hover
        } else {
            q.sub_button
        };
        painter.rect_filled(b, 0.0, fill);
        chevron(ui, b.center(), 10.0, is_up, q.dim);
        if br.clicked() {
            *v = (*v + if is_up { step } else { -step }).clamp(min, max);
            ui.data_mut(|d| d.remove::<String>(buf_id));
        }
    }
    if ui.rect_contains_pointer(r) {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            *v = (*v + if scroll > 0.0 { step } else { -step }).clamp(min, max);
        }
    }
    resp
}

/// A `QComboBox`: the current label in a field with a drop-down chevron;
/// a click lists the options (the highlighted row in the selection
/// colour). Returns true when the choice changed.
pub fn combo(ui: &mut Ui, r: Rect, id: Id, current: &mut usize, labels: &[&str]) -> bool {
    combo_in(
        ui,
        r,
        id,
        current,
        labels.len(),
        |i| Entry::plain(labels[i]),
        None,
    )
}

/// [`combo`] under a box to type in: its list and arrow, without the text.
pub fn edit_combo(ui: &mut Ui, r: Rect, id: Id, current: &mut usize, labels: &[&str]) -> bool {
    combo_in(
        ui,
        r,
        id,
        current,
        labels.len(),
        |i| Entry::plain(labels[i]),
        Some(""),
    )
}

/// A line of a drop-down.
#[derive(Clone, Copy)]
pub struct Entry<'a> {
    pub text: &'a str,
    /// How much of its start is a name, in bytes.
    pub name: usize,
    /// It can be picked.
    pub can: bool,
}

impl<'a> Entry<'a> {
    fn plain(text: &'a str) -> Entry<'a> {
        Entry {
            text,
            name: 0,
            can: true,
        }
    }

    /// From the left, `at` being the middle of its height.
    fn draw(&self, ui: &Ui, painter: &egui::Painter, at: egui::Pos2, on_accent: bool) {
        let q = p();
        let rest = match (self.can, on_accent) {
            (false, _) => q.note,
            (true, true) => Color32::WHITE,
            (true, false) => q.text,
        };
        // (The highlighted row is a dark accent itself.)
        let name = match (self.can, on_accent) {
            (false, _) => q.note,
            (true, true) => q.accent.lerp_to_gamma(Color32::WHITE, 0.5),
            (true, false) => q.accent,
        };
        let mut job = egui::text::LayoutJob::default();
        let (a, b) = self.text.split_at(self.name);
        for (part, colour) in [(a, name), (b, rest)] {
            if !part.is_empty() {
                job.append(part, 0.0, egui::TextFormat::simple(font(ui), colour));
            }
        }
        let g = ui.fonts_mut(|f| f.layout_job(job));
        let r = Align2::LEFT_CENTER.anchor_size(at, g.size());
        painter.galley(r.min, g, rest);
    }
}

fn combo_in<'a>(
    ui: &mut Ui,
    r: Rect,
    id: Id,
    current: &mut usize,
    count: usize,
    entry: impl Fn(usize) -> Entry<'a>,
    shown: Option<&str>,
) -> bool {
    let q = p();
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
    chevron(ui, drop.center() - vec2(4.0, 0.0), 12.0, false, q.dim);
    if shown.is_some() || *current < count {
        let clip = Rect::from_min_max(r.min, pos2(drop.min.x - 2.0, r.max.y));
        let painter = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
        let at = pos2(r.min.x + 10.0, r.center().y);
        let closed = |shown| Entry::plain(shown).draw(ui, &painter, at, false);
        match shown {
            Some(shown) => closed(shown),
            None => entry(*current).draw(ui, &painter, at, false),
        }
    }
    let mut changed = false;
    egui::Popup::menu(&resp)
        .id(id.with("popup"))
        .width(r.width())
        .gap(4.0)
        .frame(
            egui::Frame::NONE
                .fill(q.popup)
                .stroke(Stroke::new(1.0, q.popup_border))
                .inner_margin(4.0),
        )
        .show(|ui| {
            ui.set_min_width(r.width() - 6.0);
            let h = r.height() - 4.0;
            for i in 0..count {
                let e = entry(i);
                let (row, rr) = ui.allocate_exact_size(vec2(r.width() - 6.0, h), Sense::click());
                let sel = e.can
                    && (rr.hovered()
                        || (i == *current && !ui.rect_contains_pointer(ui.min_rect())));
                if sel {
                    ui.painter().rect_filled(row, 0.0, q.select);
                }
                let at = pos2(row.min.x + 8.0, row.center().y);
                e.draw(ui, ui.painter(), at, sel);
                if rr.clicked() && e.can {
                    changed = *current != i;
                    *current = i;
                    ui.close();
                }
            }
        });
    changed
}

/// A horizontal `QSlider` 0..=100: a 4 px groove (the accent left of the
/// handle) and a square white handle. Dragging or clicking sets `v`.
pub fn slider(ui: &mut Ui, r: Rect, id: Id, v: &mut i64) -> Response {
    let (resp, to) = slider_at(ui, r, id, *v as f32 / 100.0, 0, false);
    if let Some(t) = to {
        *v = (t * 100.0).round() as i64;
    }
    resp
}

/// The same with `stops` places to stand, each marked; its handle is at `t`,
/// 0 to 1. The stop it is dragged or clicked to, if it is. `dim`: what it sets
/// does nothing now.
pub fn stepped(ui: &mut Ui, r: Rect, id: Id, t: f32, stops: usize, dim: bool) -> (Response, Option<usize>) {
    let (resp, to) = slider_at(ui, r, id, t, stops, dim);
    let last = stops.saturating_sub(1) as f32;
    (resp, to.map(|t| (t * last).round() as usize))
}

fn slider_at(ui: &mut Ui, r: Rect, id: Id, t: f32, stops: usize, dim: bool) -> (Response, Option<f32>) {
    let q = p();
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let (x0, x1) = (r.min.x + 6.0, r.max.x - 6.0);
    let to = (resp.interact_pointer_pos())
        .filter(|_| resp.dragged() || resp.clicked())
        .map(|at| ((at.x - x0) / (x1 - x0)).clamp(0.0, 1.0));
    let hx = x0 + (x1 - x0) * to.filter(|_| stops == 0).unwrap_or(t).clamp(0.0, 1.0);
    let cy = r.center().y;
    let painter = ui.painter();
    for i in 0..stops {
        let x = x0 + (x1 - x0) * i as f32 / (stops - 1).max(1) as f32;
        let mark = Rect::from_center_size(pos2(x, cy), vec2(2.0, 10.0));
        painter.rect_filled(mark, 0.0, q.field);
    }
    let groove = Rect::from_min_max(pos2(r.min.x, cy - 2.0), pos2(r.max.x, cy + 2.0));
    painter.rect_filled(groove, 0.0, q.field);
    painter.rect_filled(
        Rect::from_min_max(groove.min, pos2(hx, groove.max.y)),
        0.0,
        if dim { q.dim } else { q.accent },
    );
    let hw = if resp.hovered() || resp.dragged() {
        7.0
    } else {
        6.0
    };
    painter.rect_filled(
        Rect::from_center_size(pos2(hx, cy), vec2(hw * 2.0, 14.0)),
        0.0,
        if dim { q.dim } else { Color32::WHITE },
    );
    (resp, to)
}

/// A `QPushButton`: a field-coloured fill; the default button is filled
/// with the accent, its text white and bold.
pub fn button(ui: &mut Ui, r: Rect, id: Id, text: &str, default: bool) -> Response {
    let q = p();
    button_in(ui, r, id, text, default, [q.accent, q.accent_hover])
}

/// `button`, the default one filled with these: at rest, and under the pointer.
pub fn button_in(
    ui: &mut Ui,
    r: Rect,
    id: Id,
    text: &str,
    default: bool,
    [fill, over]: [Color32; 2],
) -> Response {
    let q = p();
    let resp = ui.interact(r, id, Sense::click());
    let down = resp.is_pointer_button_down_on();
    let painter = ui.painter();
    let fill = match (default, down, resp.hovered()) {
        (true, _, true) => over,
        (true, _, _) => fill,
        (false, true, _) => q.field_down,
        (false, _, true) => q.field_hover,
        _ => q.field,
    };
    painter.rect_filled(r, 0.0, fill);
    let f = if default { bold(ui) } else { font(ui) };
    painter.text(
        r.center(),
        Align2::CENTER_CENTER,
        text,
        f,
        if default { Color32::WHITE } else { q.text },
    );
    resp
}

/// A field-coloured button with white bold text.
pub fn strong_button(ui: &mut Ui, r: Rect, id: Id, text: &str) -> Response {
    let q = p();
    let resp = ui.interact(r, id, Sense::click());
    let fill = if resp.is_pointer_button_down_on() {
        q.field_down
    } else if resp.hovered() {
        q.strong_hover
    } else {
        q.strong
    };
    let painter = ui.painter();
    painter.rect_filled(r, 0.0, fill);
    painter.text(
        r.center(),
        Align2::CENTER_CENTER,
        text,
        bold(ui),
        Color32::WHITE,
    );
    resp
}

/// A `QGroupBox` for the box at `r` (its widget rect): a card with the bold
/// title inside it, 15 px in; a `border` other than the palette's (the
/// Cache group's red) becomes a thin outline.
pub fn group_frame(ui: &Ui, r: Rect, title: &str, border: Color32) {
    let q = p();
    let b = bold(ui);
    let th = b.size * 1.2;
    let painter = ui.painter();
    let card = Rect::from_min_max(pos2(r.min.x, r.min.y + 2.0), r.max);
    painter.rect_filled(card, 0.0, q.card);
    if border != q.border {
        painter.rect_stroke(
            card,
            0.0,
            Stroke::new(1.0, border.gamma_multiply(0.7)),
            StrokeKind::Inside,
        );
    }
    painter.text(
        pos2(r.min.x + 15.0, r.min.y + th * 0.5 + 6.0),
        Align2::LEFT_CENTER,
        title,
        b,
        q.text,
    );
}

/// Inner margins of a group box's layout: from its widget rect to its
/// contents (title row above).
pub const GROUP_LEFT: f32 = 17.0;
pub const GROUP_TOP: f32 = 27.0;
pub const GROUP_BOTTOM: f32 = 17.0;

/// How tall every set of tabs is, and how wide one down a left edge: the 2D
/// views' (owner's decision, 2026-12-22). More only for a font too big for it.
pub fn tab_height(ui: &Ui) -> f32 {
    (font(ui).size * 1.35).ceil().max(25.0)
}

/// A `QTabBar` (the Settings window's): field-coloured tabs 6 px apart,
/// the current one the accent with white bold text. Returns the bar's height.
pub fn tab_bar(ui: &mut Ui, at: egui::Pos2, id: Id, titles: &[&str], current: &mut usize) -> f32 {
    let q = p();
    let f = font(ui);
    let h = tab_height(ui);
    let mut x = at.x;
    for (i, t) in titles.iter().enumerate() {
        let w = text_width(ui, t, &f) + 24.0;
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
        painter.rect_filled(r, 0.0, fill);
        let tf = if i == *current { bold(ui) } else { f.clone() };
        painter.text(r.center(), Align2::CENTER_CENTER, *t, tf, fg);
        x += w + 6.0;
    }
    h
}

/// The side tabs' fills: the chosen one the property page tabs' green.
pub const SIDE_TAB_CHOSEN: Color32 = Color32::from_rgb(0x42, 0x5f, 0x5d);
const SIDE_TAB_FILL: Color32 = Color32::from_rgb(0x30, 0x30, 0x30);
const SIDE_TAB_HOVER: Color32 = Color32::from_rgb(0x3c, 0x3c, 0x3c);

/// [`tab_bar`] standing on its side down the left edge (Qt's `West` tabs):
/// each title reads bottom to top. Returns the strip's width.
/// Its tabs are drawn in, as far as their titles allow, to be no taller than
/// `tall`.
pub fn vertical_tab_bar_in(
    ui: &mut Ui,
    at: egui::Pos2,
    id: Id,
    titles: &[&str],
    current: &mut usize,
    tall: f32,
) -> f32 {
    let q = p();
    let f = font(ui);
    let n = titles.len() as f32;
    let words: f32 = titles.iter().map(|t| text_width(ui, t, &bold(ui))).sum();
    // Smaller words where even close together they are too long.
    let shrink = ((tall - n * 6.0 - (n - 1.0) * 2.0) / words.max(1.0)).clamp(0.7, 1.0);
    let small = |f: FontId| FontId::new(f.size * shrink, f.family);
    let (f, thick) = (small(f), small(bold(ui)));
    let words = words * shrink;
    let spare = (tall - words) / (n * 24.0 + (n - 1.0) * 6.0);
    let (pad, gap) = (24.0 * spare.clamp(0.25, 1.0), 6.0 * spare.clamp(0.35, 1.0));
    let w = tab_height(ui);
    let mut y = at.y;
    for (i, t) in titles.iter().enumerate() {
        let tf = if i == *current {
            thick.clone()
        } else {
            f.clone()
        };
        // Bold when chosen: measured bold either way, so no tab moves.
        let h = text_width(ui, t, &thick) + pad;
        let r = Rect::from_min_size(pos2(at.x, y), vec2(w, h));
        let resp = ui.interact(r, id.with(i), Sense::click());
        if resp.clicked() {
            *current = i;
        }
        // Not orange: the chosen tab is the page tabs' green, the rest dark
        // grey, so the strip does not pull the eye from the page.
        let (fill, fg) = if i == *current {
            (SIDE_TAB_CHOSEN, Color32::WHITE)
        } else if resp.hovered() {
            (SIDE_TAB_HOVER, q.dim)
        } else {
            (SIDE_TAB_FILL, q.dim)
        };
        let painter = ui.painter();
        painter.rect_filled(r, 0.0, fill);
        let galley = painter.layout_no_wrap(t.to_string(), tf, fg);
        let size = galley.size();
        let origin = pos2(r.center().x - size.y / 2.0, r.center().y + size.x / 2.0);
        painter.add(
            egui::epaint::TextShape::new(origin, galley, fg)
                .with_angle(-std::f32::consts::FRAC_PI_2),
        );
        y += h + gap;
    }
    w
}

/// `galley` turned a quarter clockwise (reading top to bottom), centred
/// on `cx`, starting at `top`: the vertical toolbar's Play label.
pub fn turned_text(
    painter: &egui::Painter,
    cx: f32,
    top: f32,
    galley: std::sync::Arc<egui::Galley>,
    colour: Color32,
) {
    // Turned, its anchor is its top-left, at the right of its line.
    let tx = cx + galley.size().y / 2.0;
    painter.add(
        egui::epaint::TextShape::new(pos2(tx, top), galley, colour)
            .with_angle(std::f32::consts::FRAC_PI_2),
    );
}

/// The width of a strip of [`vertical_button`]s.
pub fn vertical_strip_width(ui: &Ui) -> f32 {
    (font(ui).size * 1.35 + 10.0).round()
}

/// The height a [`vertical_button`] with `text` takes (a square for no text).
pub fn vertical_button_height(ui: &Ui, text: &str) -> f32 {
    let w = vertical_strip_width(ui);
    if text.is_empty() {
        w
    } else {
        (text_width(ui, text, &bold(ui)) + 16.0).max(w)
    }
}

/// A button drawn like a [`vertical_tab_bar`] tab: `on` looks chosen, the
/// text (if any) reads bottom to top. Icons are the caller's, on the
/// returned rect's centre, in the returned colour.
pub fn vertical_button(
    ui: &mut Ui,
    r: Rect,
    id: Id,
    text: &str,
    on: bool,
    enabled: bool,
    tip: &str,
) -> (egui::Response, Color32) {
    let q = p();
    let resp = ui.interact(
        r,
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let (fill, fg) = if on {
        (SIDE_TAB_CHOSEN, Color32::WHITE)
    } else if enabled && resp.hovered() {
        (SIDE_TAB_HOVER, q.text)
    } else {
        (SIDE_TAB_FILL, if enabled { q.dim } else { q.note })
    };
    let painter = ui.painter();
    painter.rect_filled(r, 0.0, fill);
    if !text.is_empty() {
        // Bold and turned like the vertical toolbar's Play label.
        let galley = painter.layout_no_wrap(text.to_string(), bold(ui), fg);
        let top = r.center().y - galley.size().x / 2.0;
        turned_text(painter, r.center().x, top, galley, fg);
    }
    let resp = if tip.is_empty() {
        resp
    } else {
        resp.on_hover_text(tip)
    };
    (resp, fg)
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

/// The one colour button: a bar of the colour itself that opens the picker.
/// `changed()` while the picker moves it.
pub fn colour_button(ui: &mut Ui, rgb: &mut [u8; 3], enabled: bool) -> Response {
    colour_button_high(ui, rgb, enabled, 32.0)
}

/// The same in a row `high`.
pub fn colour_button_high(ui: &mut Ui, rgb: &mut [u8; 3], enabled: bool, high: f32) -> Response {
    let wide = ui.available_width().clamp(40.0, 200.0);
    ui.scope(|ui| {
        ui.spacing_mut().interact_size = vec2(wide, high);
        ui.add_enabled_ui(enabled, |ui| {
            egui::color_picker::color_edit_button_srgb(ui, rgb)
        })
        .inner
    })
    .inner
}

/// The picker [`colour_button`] opens, under a button of another look.
/// Whether it is open.
pub fn colour_popup(button: &Response, rgb: &mut [u8; 3]) -> bool {
    let mut c = Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
    let open = egui::Popup::menu(button)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            // (egui's own width for its colour button's picker.)
            ui.spacing_mut().slider_width = 275.0;
            egui::color_picker::color_picker_color32(ui, &mut c, egui::color_picker::Alpha::Opaque);
        });
    *rgb = [c.r(), c.g(), c.b()];
    open.is_some()
}

/// [`colour_button`] on a colour of 0..1 floats: the new one, if changed.
pub fn colour_button_01(ui: &mut Ui, c: [f64; 3], enabled: bool) -> (Response, Option<[f64; 3]>) {
    let was = c.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    let mut rgb = was;
    let r = colour_button(ui, &mut rgb, enabled);
    (r, (rgb != was).then(|| rgb.map(|v| f64::from(v) / 255.0)))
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

/// Every menu's spacing, called first in its body: lines of 21 px with
/// nothing between them, one line an entry.
pub fn menu(ui: &mut Ui) {
    let line = (font(ui).size * 1.45).round();
    let s = ui.spacing_mut();
    s.item_spacing.y = 0.0;
    s.interact_size.y = line;
    s.button_padding = vec2(8.0, 0.0);
    s.icon_width = 13.0;
    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
    ui.set_min_width(110.0);
}

/// A tiny cog wheel about `at`, 11 px across. (The font has none.)
pub fn cog(painter: &egui::Painter, at: egui::Pos2, colour: Color32) {
    let stroke = Stroke::new(1.7, colour);
    painter.circle_stroke(at, 3.1, stroke);
    for i in 0..8 {
        let out = egui::Vec2::angled(std::f32::consts::TAU * i as f32 / 8.0);
        painter.line_segment([at + out * 3.6, at + out * 5.6], stroke);
    }
}

/// The 2D views' right-click menu's strip along its top (Fio's orange),
/// and its submenus' (Fio's green), as `view_2d.CONTEXT_MENU_STYLE`.
pub const MENU_STRIP: Color32 = Color32::from_rgb(0xFF, 0x8C, 0x00);
pub const SUBMENU_STRIP: Color32 = Color32::from_rgb(0x4C, 0xAF, 0x50);

/// Paint a 3 px `colour` strip along the top of the menu `ui` is the body
/// of (call after its contents: the frame is the body plus the menu
/// margin).
pub fn menu_strip(ui: &Ui, colour: Color32) {
    let m = ui.spacing().menu_margin;
    let r = ui.min_rect();
    let top = r.min.y - m.topf();
    let strip = Rect::from_min_max(
        pos2(r.min.x - m.leftf(), top),
        pos2(r.max.x + m.rightf(), top + 3.0),
    );
    ui.ctx()
        .layer_painter(ui.layer_id())
        .rect_filled(strip, 0.0, colour);
}

/// A dialog's strip along the top of its title bar, at the menu strip's
/// 3 px: the 2D menu's orange (`MENU_STRIP`) on a dialog, its submenus'
/// green (`SUBMENU_STRIP`) on a child dialog (one opened from another
/// dialog), so every dialog reads as one family with the menus.
pub fn title_strip(ctx: &egui::Context, shown: &Response, colour: Color32) {
    let r = shown.rect;
    let strip = Rect::from_min_max(r.min, pos2(r.max.x, r.min.y + 3.0));
    ctx.layer_painter(shown.layer_id)
        .rect_filled(strip, 0.0, colour);
    let (id, pass) = (Id::NULL.with("dialogs-shown"), ctx.cumulative_pass_nr());
    ctx.data_mut(|d| {
        let was = d.get_temp_mut_or_default::<(u64, Vec<Rect>)>(id);
        if was.0 != pass {
            *was = (pass, Vec::new());
        }
        was.1.push(r);
    });
}

/// Where the dialogs of the last pass are (the grey start leaves them their
/// colours).
pub fn dialogs_shown(ctx: &egui::Context) -> Vec<Rect> {
    let (pass, rects) = ctx
        .data(|d| d.get_temp::<(u64, Vec<Rect>)>(Id::NULL.with("dialogs-shown")))
        .unwrap_or_default();
    // (The pass has ended by the time this is asked.)
    if pass + 1 >= ctx.cumulative_pass_nr() {
        rects
    } else {
        Vec::new()
    }
}

/// `show` for the editor's dialogs: egui's, then the title strip
/// (`title_strip`). Every `egui::Window` and `egui::Modal` the editor opens
/// is shown through this: `show_dialog` for a dialog (orange),
/// `show_child_dialog` for one opened from another dialog (green).
pub trait ShowDialog: Sized {
    type Shown<R>;
    fn show_strip<R>(
        self,
        ctx: &egui::Context,
        colour: Color32,
        add_contents: impl FnOnce(&mut Ui) -> R,
    ) -> Self::Shown<R>;
    fn show_dialog<R>(
        self,
        ctx: &egui::Context,
        add_contents: impl FnOnce(&mut Ui) -> R,
    ) -> Self::Shown<R> {
        self.show_strip(ctx, MENU_STRIP, add_contents)
    }
    fn show_child_dialog<R>(
        self,
        ctx: &egui::Context,
        add_contents: impl FnOnce(&mut Ui) -> R,
    ) -> Self::Shown<R> {
        self.show_strip(ctx, SUBMENU_STRIP, add_contents)
    }
}

impl ShowDialog for egui::Window<'_> {
    type Shown<R> = Option<egui::InnerResponse<Option<R>>>;
    fn show_strip<R>(
        self,
        ctx: &egui::Context,
        colour: Color32,
        add_contents: impl FnOnce(&mut Ui) -> R,
    ) -> Self::Shown<R> {
        let shown = self.show(ctx, add_contents);
        if let Some(s) = &shown {
            title_strip(ctx, &s.response, colour);
        }
        shown
    }
}

impl ShowDialog for egui::Modal {
    type Shown<R> = egui::ModalResponse<R>;
    fn show_strip<R>(
        self,
        ctx: &egui::Context,
        colour: Color32,
        add_contents: impl FnOnce(&mut Ui) -> R,
    ) -> Self::Shown<R> {
        let shown = self.show(ctx, add_contents);
        title_strip(ctx, &shown.response, colour);
        shown
    }
}

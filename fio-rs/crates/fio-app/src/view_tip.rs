//! Tip messages in the 3D view (`engine/view_tool_tips.py`, `paint_tip`): a
//! dark box, an orange title, white text, grey keys under them, and its own
//! small close button, which hides the tip and not the tool it is about.

use egui::{pos2, vec2, Color32, FontId, Pos2, Rect, Stroke};

pub(crate) struct Tip<'a> {
    pub title: &'a str,
    pub text: &'a str,
    pub hint: &'a str,
    /// From the view's top; centred across it, or at its left.
    pub top: f32,
    pub centred: bool,
}

/// Draw it; is the mouse on its close button?
pub(crate) fn paint(painter: &egui::Painter, rect: Rect, ptr: Option<Pos2>, tip: &Tip) -> bool {
    let f = FontId::proportional(13.0);
    let lay = |s: String, c| painter.layout_no_wrap(s, f.clone(), c);
    let title = lay(format!("{}   ", tip.title), Color32::from_rgb(255, 170, 60));
    let what = lay(tip.text.to_string(), Color32::WHITE);
    let hint = painter.layout(tip.hint.into(), f.clone(), Color32::from_gray(160), (rect.width() - 40.0).max(120.0));
    let line = what.size().y + 3.0;
    let head = title.size().x + what.size().x + 26.0;
    let size = vec2(head.max(hint.size().x) + 20.0, line + hint.size().y + 14.0);
    let left = if tip.centred { ((rect.width() - size.x) * 0.5).max(8.0) } else { 8.0 };
    let r = Rect::from_min_size(rect.min + vec2(left, tip.top), size);
    painter.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(20, 20, 20, 210));
    let at = r.min + vec2(10.0, 6.0);
    let across = title.size().x;
    painter.galley(at, title, Color32::WHITE);
    painter.galley(at + vec2(across, 0.0), what, Color32::WHITE);
    painter.galley(at + vec2(0.0, line), hint, Color32::WHITE);
    let close = Rect::from_min_size(pos2(r.max.x - 20.0, r.min.y + 6.0), vec2(12.0, 12.0));
    let hot = ptr.is_some_and(|p| close.contains(p));
    painter.rect_filled(close, 0.0, Color32::from_gray(if hot { 70 } else { 40 }));
    let (x, pen) = (close.shrink(3.5), Stroke::new(1.2, Color32::from_gray(if hot { 230 } else { 140 })));
    painter.line_segment([x.left_top(), x.right_bottom()], pen);
    painter.line_segment([x.right_top(), x.left_bottom()], pen);
    hot
}

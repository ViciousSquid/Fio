//! The tabs on the two menus of a game that has one of its own: the game's,
//! by its name, and `Fio`, the pause menu (owner). They stand on the menu that
//! is up, so each is one click from the other.

use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Rect, Stroke, StrokeKind};

/// The pause menu's tab.
pub const FIO: &str = "Fio";
/// A tab's height and its text's, in view heights; and the least in points.
const HIGH: f32 = 0.034;
const LEAST: f32 = 18.0;
const ORANGE: Color32 = Color32::from_rgb(240, 128, 0);
const GREY: Color32 = Color32::from_rgb(110, 110, 110);

/// Which menu is up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Up {
    Game,
    Fio,
}

/// Draws both on the top edge of `menu`, inside `view`, and gives back where
/// the other menu's is. `at`: the pointer.
pub fn draw(
    painter: &Painter,
    view: Rect,
    menu: Rect,
    game: &str,
    up: Up,
    at: Option<egui::Pos2>,
) -> Rect {
    let high = (view.height() * HIGH).max(LEAST).round();
    let font = FontId::proportional((high * 0.72).round());
    let top = (menu.min.y - high).max(view.min.y).round();
    let mut x = menu.min.x.max(view.min.x).round();
    let mut other = Rect::NOTHING;
    for (name, of) in [(game, Up::Game), (FIO, Up::Fio)] {
        let text = painter.layout_no_wrap(name.into(), font.clone(), Color32::WHITE);
        // (A long title leaves room for the other.)
        let wide = (text.size().x + high)
            .clamp(high * 2.5, (view.width() * 0.4).max(high * 2.5))
            .round();
        let r = Rect::from_min_size(pos2(x, top), vec2(wide, high));
        let on = of == up;
        let lit = !on && at.is_some_and(|p| r.contains(p));
        let (pen, fill, ink) = match (on, lit) {
            (true, _) => (ORANGE, Color32::from_rgb(70, 45, 20), Color32::WHITE),
            (_, true) => (ORANGE, Color32::from_rgb(45, 45, 50), Color32::WHITE),
            _ => (
                GREY,
                Color32::from_rgb(28, 28, 32),
                Color32::from_rgb(200, 200, 200),
            ),
        };
        painter.rect(
            r,
            0.0,
            fill,
            Stroke::new(if on { 2.0 } else { 1.0 }, pen),
            StrokeKind::Inside,
        );
        let within = painter.with_clip_rect(r.shrink(2.0).intersect(painter.clip_rect()));
        within.text(r.center(), Align2::CENTER_CENTER, name, font.clone(), ink);
        if !on {
            other = r;
        }
        x += wide + 4.0;
    }
    other
}

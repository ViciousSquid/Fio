//! The GUI Editor's canvas (`editor/gui_editor.py::GuiCanvas`): the GUI as
//! the game draws it with the selection over it, and the mouse on it.

use crate::gui_editor_ui::{picture, Act, Win};
use egui::{pos2, vec2, Color32, CursorIcon, Id, Rect, Sense, Stroke, StrokeKind};
use fio_app::gui_bake::{glass_rect, SCANLINE_PERIOD};
use fio_app::gui_canvas::Scene;
use fio_json::{Map, Value};
use fio_sim::{gui, gui_edit};
use fio_world::World;

/// Half the size of a resize handle's grip, and its drawn size.
const HANDLE: f32 = 7.0;
const MARGIN: f32 = 24.0;
const BACK: Color32 = Color32::from_rgb(38, 40, 44);
const SELECTED: Color32 = Color32::from_rgb(255, 170, 40);

/// Canvas pixels on the screen.
#[derive(Clone, Copy)]
struct View {
    scale: f32,
    origin: egui::Pos2,
}

impl View {
    /// `_view()`: fitted in `r`, a margin round it.
    fn new(r: Rect, layout: &Map) -> View {
        let (cw, ch) = gui::canvas_size(layout);
        let s = vec2(cw as f32, ch as f32);
        let scale = ((r.width() - 2.0 * MARGIN) / s.x)
            .min((r.height() - 2.0 * MARGIN) / s.y)
            .max(0.05);
        View {
            scale,
            origin: r.center() - s * scale * 0.5,
        }
    }

    fn rect(&self, (x, y, w, h): (f64, f64, f64, f64)) -> Rect {
        let at = self.origin + vec2(x as f32, y as f32) * self.scale;
        Rect::from_min_size(at, vec2(w as f32, h as f32) * self.scale)
    }

    fn canvas(&self, p: egui::Pos2) -> (f64, f64) {
        let d = (p - self.origin) / self.scale;
        (f64::from(d.x), f64::from(d.y))
    }
}

fn handles(r: Rect) -> [(&'static str, egui::Pos2); 8] {
    let c = r.center();
    [
        ("nw", r.min),
        ("n", pos2(c.x, r.min.y)),
        ("ne", pos2(r.max.x, r.min.y)),
        ("e", pos2(r.max.x, c.y)),
        ("se", r.max),
        ("s", pos2(c.x, r.max.y)),
        ("sw", pos2(r.min.x, r.max.y)),
        ("w", pos2(r.min.x, c.y)),
    ]
}

fn handle_at(r: Rect, p: egui::Pos2) -> Option<&'static str> {
    let near = |h: egui::Pos2| (h.x - p.x).abs() <= HANDLE && (h.y - p.y).abs() <= HANDLE;
    handles(r)
        .into_iter()
        .find(|(_, h)| near(*h))
        .map(|(n, _)| n)
}

pub(crate) fn draw(
    ui: &mut egui::Ui,
    r: Rect,
    w: &mut Win,
    id: Id,
    world: &World,
    acts: &mut Vec<Act>,
) {
    while let Some(b) = w.baker.take() {
        let ctx = ui.ctx();
        let name = |n: &str| format!("gui_canvas_{}_{n}", w.id);
        w.pictures.still = Some(picture(ctx, name("still"), &b.still));
        w.pictures.inverse = b.inverse.as_ref().map(|p| picture(ctx, name("inverse"), p));
        w.pictures.moving = b
            .moving
            .iter()
            .map(|(i, p)| (*i, picture(ctx, name("moving"), p)))
            .collect();
        w.turn = b.next;
    }
    // A GIF's next frame.
    if let (Some(at), false) = (w.turn, w.baker.working()) {
        let now = w.started.elapsed().as_secs_f64();
        if now >= at {
            let (layout, views) = (w.shown(), w.views.clone());
            w.baker.show(Scene { layout, views, now });
        } else {
            ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(at - now));
        }
    }
    let resp = ui.interact(r, id, Sense::click_and_drag());
    let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
    p.rect_filled(r, 0.0, BACK);
    if !w.live {
        let font = crate::qt::font(ui);
        p.text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            "No GUI",
            font,
            Color32::from_gray(200),
        );
        return;
    }
    let layout = w.shown();
    let view = View::new(r, &layout);
    if w.trial.is_some() {
        preview_mouse(ui, &resp, w, view, world);
    } else {
        edit_mouse(ui, &resp, w, view, acts);
    }
    // What the mouse did shows at once.
    let layout = w.shown();
    let view = View::new(r, &layout);
    paint(ui, &p, w, &layout, view);
}

/// `mousePressEvent` ... while designing.
fn edit_mouse(ui: &egui::Ui, resp: &egui::Response, w: &mut Win, view: View, acts: &mut Vec<Act>) {
    let selected = w.design.element().map(|e| view.rect(gui::element_rect(e)));
    let (pos, pressed, down) = ui.input(|i| {
        (
            i.pointer.interact_pos(),
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
        )
    });
    let Some(pos) = pos else { return };
    if pressed && (resp.is_pointer_button_down_on() || resp.clicked()) {
        // A field being typed in is left (its text is in the map already).
        ui.memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
        let at = view.canvas(pos);
        let held = selected.and_then(|s| handle_at(s, pos));
        if let (Some(h), Some(e)) = (held, w.design.element()) {
            w.drag = Some((h, at, gui::element_rect(e)));
        } else {
            let under = w.design.under(at.0, at.1);
            w.design.select(under);
            w.clear_said();
            w.tab = 0;
            w.drag = w
                .design
                .element()
                .map(|e| ("move", at, gui::element_rect(e)));
        }
        w.new_drag();
    } else if let Some((handle, start, rect)) = w.drag {
        if down {
            let at = view.canvas(pos);
            // Only a mouse that moves snaps (a plain click selects).
            let moved = at != start
                || w.design
                    .element()
                    .is_some_and(|e| gui::element_rect(e) != rect);
            if moved
                && w.design
                    .drag(handle, rect, (at.0 - start.0, at.1 - start.1))
            {
                let label = if handle == "move" {
                    "Move GUI Element"
                } else {
                    "Resize GUI Element"
                };
                acts.push(Act::Edit(label, true));
            }
        } else {
            w.drag = None;
        }
    }
    if resp.double_clicked() && w.design.element().is_some() {
        w.focus_text = true;
    }
    if resp.hovered() || w.drag.is_some() {
        let handle = w
            .drag
            .map(|d| d.0)
            .or_else(|| selected.and_then(|s| handle_at(s, pos)));
        let inside = selected.is_some_and(|s| s.contains(pos));
        ui.ctx().set_cursor_icon(match handle {
            Some("nw" | "se") => CursorIcon::ResizeNwSe,
            Some("ne" | "sw") => CursorIcon::ResizeNeSw,
            Some("e" | "w") => CursorIcon::ResizeHorizontal,
            Some("n" | "s") => CursorIcon::ResizeVertical,
            Some(_) => CursorIcon::Move,
            None if inside => CursorIcon::Move,
            None => CursorIcon::Default,
        });
    }
}

/// The mouse as the player's cursor.
fn preview_mouse(ui: &egui::Ui, resp: &egui::Response, w: &mut Win, view: View, world: &World) {
    let (pos, pressed, released) = ui.input(|i| {
        (
            i.pointer.interact_pos(),
            i.pointer.primary_pressed(),
            i.pointer.primary_released(),
        )
    });
    let over = pos.filter(|_| resp.contains_pointer() || w.pressed.is_some());
    w.hover = over.and_then(|p| {
        let (x, y) = view.canvas(p);
        w.hit(x, y, world)
    });
    if pressed && (resp.is_pointer_button_down_on() || resp.clicked()) {
        w.pressed = w.hover;
    }
    if released {
        if let Some(hit) = w.pressed.take() {
            if w.hover == Some(hit) {
                w.press(world, hit);
            }
        }
    }
}

fn paint(ui: &egui::Ui, p: &egui::Painter, w: &Win, layout: &Map, view: View) {
    let (cw, ch) = gui::canvas_size(layout);
    let (fw, fh) = (cw as f64, ch as f64);
    let target = view.rect((0.0, 0.0, fw, fh));
    let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    if let Some(t) = &w.pictures.still {
        p.image(t.id(), target, whole, Color32::WHITE);
    }
    let seconds = w.started.elapsed().as_secs_f64();
    for (i, t) in &w.pictures.moving {
        let Some(e) = gui::elements(layout).get(*i).and_then(Value::as_object) else {
            continue;
        };
        let (du, dv, alpha) = gui_edit::animation_offset(e, seconds);
        if alpha <= 0.0 {
            continue;
        }
        let r = view.rect(gui::element_rect(e));
        let clip = p.with_clip_rect(r.intersect(p.clip_rect()));
        // Scrolled by (du, dv) of its own size, wrapping round.
        let at = r.translate(-vec2(du as f32 * r.width(), dv as f32 * r.height()));
        for dx in [-1.0, 0.0, 1.0] {
            for dy in [-1.0, 0.0, 1.0] {
                let r = at.translate(vec2(dx * r.width(), dy * r.height()));
                if r.intersects(clip.clip_rect()) {
                    clip.image(t.id(), r, whole, Color32::WHITE);
                }
            }
        }
    }
    if !w.pictures.moving.is_empty() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
    }
    let terminal = gui::is_terminal(layout);
    if terminal {
        scanlines(p, layout, view);
    }
    if w.show_grid {
        let line = Stroke::new(1.0, Color32::from_white_alpha(28));
        let step = w.design.grid.max(2) as usize;
        for x in (0..=cw).step_by(step) {
            p.vline(
                view.rect((x as f64, 0.0, 0.0, 0.0)).min.x,
                target.y_range(),
                line,
            );
        }
        for y in (0..=ch).step_by(step) {
            p.hline(
                target.x_range(),
                view.rect((0.0, y as f64, 0.0, 0.0)).min.y,
                line,
            );
        }
    }
    if w.trial.is_some() {
        if let Some(lit) = w.lit(layout) {
            let r = view.rect(lit);
            // A terminal's in inverse video, as the 3D view draws it.
            if let Some(t) = w.pictures.inverse.as_ref().filter(|_| terminal) {
                let uv = |v: egui::Pos2| ((v - target.min) / target.size()).to_pos2();
                p.image(
                    t.id(),
                    r,
                    Rect::from_min_max(uv(r.min), uv(r.max)),
                    Color32::WHITE,
                );
                if w.pressed.is_some() {
                    p.rect_filled(r, 0.0, Color32::from_black_alpha(90));
                }
            } else {
                let c = if w.pressed.is_some() {
                    Color32::from_black_alpha(70)
                } else {
                    Color32::from_white_alpha(46)
                };
                p.rect_filled(r, 0.0, c);
            }
        }
    } else {
        outlines(p, w, layout, view);
    }
    p.rect_stroke(
        target,
        0.0,
        Stroke::new(1.0, Color32::from_rgb(120, 120, 130)),
        StrokeKind::Middle,
    );
}

/// `_paint_scanlines`: those the 3D view's shader draws on the glass.
fn scanlines(p: &egui::Painter, layout: &Map, view: View) {
    let (gx, gy, gw, gh) = glass_rect(layout);
    let glass = view.rect((gx, gy, gw, gh));
    if SCANLINE_PERIOD as f32 * view.scale < 2.0 {
        p.rect_filled(glass, 0.0, Color32::from_black_alpha(40));
        return;
    }
    let p = p.with_clip_rect(glass.intersect(p.clip_rect()));
    let mut y = gy;
    while y < gy + gh {
        let half = SCANLINE_PERIOD * 0.5;
        p.rect_filled(
            view.rect((gx, y + half, gw, half)),
            0.0,
            Color32::from_black_alpha(44),
        );
        y += SCANLINE_PERIOD;
    }
}

fn outlines(p: &egui::Painter, w: &Win, layout: &Map, view: View) {
    let page = w.page();
    let thin = Stroke::new(1.0, Color32::from_white_alpha(70));
    for (i, e) in gui::elements(layout).iter().enumerate() {
        let Some(e) = e.as_object() else { continue };
        if w.design.selected == Some(i) || !gui_edit::on_page(e, &page) {
            continue;
        }
        let r = view.rect(gui::element_rect(e));
        let round = [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
            r.left_top(),
        ];
        p.extend(egui::Shape::dashed_line(&round, thin, 4.0, 2.0));
    }
    if let Some(e) = w.design.element() {
        let r = view.rect(gui::element_rect(e));
        p.rect_stroke(r, 0.0, Stroke::new(2.0, SELECTED), StrokeKind::Middle);
        for (_, h) in handles(r) {
            p.rect_filled(
                Rect::from_center_size(h, vec2(HANDLE + 1.0, HANDLE + 1.0)),
                0.0,
                SELECTED,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_canvas_is_fitted_with_a_margin_and_its_handles_are_found() {
        let layout = gui_edit::new_layout(Some([200, 100]));
        let r = Rect::from_min_size(pos2(10.0, 20.0), vec2(448.0, 400.0));
        let v = View::new(r, &layout);
        assert_eq!(v.scale, 2.0);
        assert_eq!(
            v.rect((0.0, 0.0, 200.0, 100.0)),
            Rect::from_min_size(pos2(34.0, 120.0), vec2(400.0, 200.0))
        );
        assert_eq!(v.canvas(pos2(134.0, 130.0)), (50.0, 5.0));
        let e = Rect::from_min_size(pos2(100.0, 100.0), vec2(80.0, 40.0));
        assert_eq!(handle_at(e, pos2(187.0, 146.0)), Some("se"));
        assert_eq!(handle_at(e, pos2(140.0, 94.0)), Some("n"));
        assert_eq!(handle_at(e, pos2(140.0, 120.0)), None);
    }
}

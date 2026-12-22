//! The console's `pick` in the Play view (`engine/view_picking.py`, the
//! armed pick; `engine/view_io_links.py`; `ViewTips`): the tip while a
//! click is awaited, the object under the mouse, the click, and the I/O
//! wires of what was picked.
//!
//! The world stands still meanwhile, so the wires are found once, at the
//! click; a frame only projects their ends. The picture is asked for again
//! 30 times a second only while there are wires to animate.

use std::time::{Duration, Instant};

use egui::{pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, Vec2};
use fio_app::view_links::{wires_of, Wire};
use fio_world::ObjectRef;

use crate::gfx::Camera;
use crate::hud::ConsolePickLabel;
use crate::App;

/// A wire's dots: how fast they run (pixels a second), how wide they are.
const SCROLL: f32 = 60.0;
const PEN: f32 = 4.0;
/// Dash and gap.
const DASH: f32 = 2.0 * PEN;
const OUT: Color32 = Color32::from_rgb(255, 170, 40);
const IN: Color32 = Color32::from_rgb(70, 210, 255);
/// Closer to the eye's plane than this, a wire is cut.
const NEAR: f32 = 1e-3;

/// The running `pick`.
#[derive(Default)]
pub(crate) struct ConsolePick {
    /// The currently selected Play object; `None` means a click is still armed.
    pub(crate) selected: Option<ObjectRef>,
    /// What was typed to do to it, for when the console closes.
    pub(crate) queue: Vec<&'static str>,
    /// What the mouse is on, where it was when that was looked up, and its
    /// name.
    hover: Option<(Pos2, Option<String>)>,
    /// The tip's close button was pressed: the pick goes on without it.
    tip_closed: bool,
    /// The selected object's wires, their ends and whether they lead away.
    wires: Vec<([f64; 3], [f64; 3], bool, String)>,
    since: Option<Instant>,
}

impl App {
    /// Clear the console pick and its viewport label.
    pub(crate) fn clear_console_pick(&mut self) {
        self.console_pick = None;
        self.play_hud.set_console_pick_label(None);
    }

    /// `cancel_actor_pick`: the world goes on, nothing typed happens.
    pub(crate) fn cancel_console_pick(&mut self) {
        self.clear_console_pick();
        self.want_grab = true;
        self.request_redraw();
    }

    /// What a click at `point` of the view picks (`ViewPicking.actor_at`).
    fn pick_target_at(&mut self, point: Pos2, rect: Rect) -> Option<ObjectRef> {
        let cam = self.play_cam?;
        if rect.width() <= 0.0 || rect.height() <= 0.0 {
            return None;
        }
        let at = (point - rect.min) / rect.size();
        let d = cam.ray([at.x * 2.0 - 1.0, 1.0 - at.y * 2.0], rect.width() / rect.height()).map(f64::from);
        let long = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        let s = self.session.as_mut()?;
        s.pick_at(&self.ed.world, cam.pos.map(f64::from), d.map(|v| v / long))
    }

    /// The Play view while a pick is on, under the HUD: the wires, and what
    /// the mouse, at `point`, is on.
    pub(crate) fn console_pick_frame(&mut self, painter: &Painter, rect: Rect, point: Option<Pos2>) {
        let Some(pick) = &self.console_pick else { return };
        if let (Some(cam), Some(since)) = (&self.play_cam, pick.since.filter(|_| !pick.wires.is_empty())) {
            draw_wires(painter, rect, cam, &pick.wires, since.elapsed().as_secs_f32());
            painter.ctx().request_repaint_after(Duration::from_millis(33));
        }
        let armed = pick.selected.is_none() && self.pause.is_none() && !self.ui.console_overlay;
        if armed && point != pick.hover.as_ref().map(|h| h.0) {
            let target = point.and_then(|p| self.pick_target_at(p, rect));
            let name = target.and_then(|t| self.console_pick_label(t)).map(|l| l.name);
            if let Some(pick) = self.console_pick.as_mut() {
                pick.hover = point.map(|p| (p, name));
            }
        }
    }

    /// A click in the Play view while a pick is on. With the console open it
    /// may take another object; one on nothing is only a click beside it.
    pub(crate) fn console_pick_click(&mut self, point: Option<Pos2>, rect: Rect) {
        let Some(point) = point else { return };
        if !self.ui.console_overlay {
            return self.console_pick_at(point, rect);
        }
        if self.console_pick.as_ref().is_some_and(|p| p.selected.is_some()) {
            self.whole_world();
            if let Some(target) = self.pick_target_at(point, rect) {
                self.console_picked(target);
            }
        }
    }

    /// `_draw_actor_pick_hint`: what to do now, at the top of the view.
    /// Whether the click was its close button's.
    pub(crate) fn console_pick_tip(&mut self, painter: &Painter, rect: Rect, point: Option<Pos2>, clicked: bool) -> bool {
        let Some(pick) = self.console_pick.as_mut().filter(|p| p.selected.is_none() && !p.tip_closed) else { return false };
        let text = match pick.hover.as_ref().and_then(|h| h.1.as_deref()) {
            Some(name) => format!("{name} - click to select"),
            None => "Paused: click a monster, door, mover or prop".to_string(),
        };
        let close = paint_tip(painter, rect, "PICK", &text, "Esc: cancel", point);
        if clicked && point.is_some_and(|p| close.contains(p)) {
            pick.tip_closed = true;
            return true;
        }
        false
    }

    /// A click in the Play view while the console's `pick` is armed, or on
    /// what is to be picked instead.
    pub(crate) fn console_pick_at(&mut self, point: Pos2, rect: Rect) {
        let Some(armed) = self.console_pick.as_ref().map(|p| p.selected.is_none()) else { return };
        self.whole_world();
        match self.pick_target_at(point, rect) {
            Some(target) => self.console_picked(target),
            None if armed => self.log("Info", "pick: nothing there -- click a monster, door, mover or physics prop (Esc cancels)"),
            // A click on nothing lets the world go on, as Escape does, and
            // what was typed happens.
            None => self.end_pick(),
        }
        self.request_redraw();
    }

    /// `_picked`: `target` is what the next words are for.
    pub(crate) fn console_picked(&mut self, target: ObjectRef) {
        let Some(label) = self.console_pick_label(target) else { return };
        let world = &self.ed.world;
        let ends = |w: Wire| {
            let s = self.session.as_ref()?;
            Some((s.position_now(world, w.from)?, s.position_now(world, w.to)?, w.from == target, w.text))
        };
        let wires = wires_of(world, target).into_iter().filter_map(ends).collect();
        if let Some(pick) = self.console_pick.as_mut() {
            pick.selected = Some(target);
            pick.hover = None;
            pick.wires = wires;
            pick.since = Some(Instant::now());
        }
        let uuid = |none: &str| if label.uuid.is_empty() { none.to_string() } else { label.uuid.clone() };
        self.ui.status = format!("Picked {} (UUID {})", label.name, uuid("(none)"));
        let (kind, words) = (self.pick_kind(target), self.pick_words(target));
        self.log(
            "Info",
            format!("pick: selected {kind} '{}' (UUID {}): type {words}; it happens when the console closes", label.name, uuid("none")),
        );
        self.play_hud.set_console_pick_label(Some(label));
        // Return keyboard focus to the console so the name and UUID can be
        // inspected while the same paused frame remains on screen.
        self.open_console_overlay();
        self.request_redraw();
    }

    /// `pick_label` and `_pick_uuid` of what `pick` takes: monsters, doors,
    /// movers and physics Props.
    pub(crate) fn console_pick_label(&self, target: ObjectRef) -> Option<ConsolePickLabel> {
        use fio_json::Value;
        let w = &self.ed.world;
        let (name, uuid) = match target {
            ObjectRef::Brush(h) => {
                let row = w.brushes.row(h)?;
                let on = |k: &str| w.brushes.records[row].get(k).is_some_and(Value::truthy);
                let kind = if on("is_door") { "door" } else { "mover" };
                if !on("is_door") && !on("is_mover") {
                    return None;
                }
                let name = w.brushes.records[row].get("name").and_then(Value::as_str).filter(|s| !s.is_empty());
                (name.unwrap_or(kind).to_string(), w.brushes.ids[row].to_string())
            }
            ObjectRef::Thing(h) => {
                let row = w.things.row(h)?;
                let body = || self.session.as_ref().is_some_and(|s| s.props.row_of(h).is_some());
                if !matches!(fio_app::props::token(&w.things.kind[row]).as_str(), "monster" | "deathmatchbot") && !body() {
                    return None;
                }
                let name = if w.things.names[row].is_empty() { &w.things.kind[row] } else { &w.things.names[row] };
                (name.to_string(), w.things.ids[row].to_string())
            }
        };
        Some(ConsolePickLabel { name, uuid })
    }
}

/// `paint_tip(anchor=TOP_CENTRE, top=24)`: a coloured title, a text, grey
/// keys under it, and a close button, whose place this returns.
fn paint_tip(painter: &Painter, rect: Rect, title: &str, text: &str, hint: &str, mouse: Option<Pos2>) -> Rect {
    let font = FontId::proportional(13.0);
    let lay = |s: &str, c| painter.layout_no_wrap(s.to_string(), font.clone(), c);
    let title = lay(&format!("{title}   "), Color32::from_rgb(255, 170, 60));
    let text = lay(text, Color32::WHITE);
    let hint = lay(hint, Color32::from_gray(160));
    let row = text.size().y + 3.0;
    let across = title.size().x;
    let size = vec2((across + text.size().x + 26.0).max(hint.size().x) + 20.0, 2.0 * row + 12.0);
    let r = Rect::from_min_size(pos2((rect.center().x - size.x / 2.0).max(rect.min.x + 8.0), rect.min.y + 24.0), size);
    painter.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(20, 20, 20, 210));
    let at = r.min + vec2(10.0, 6.0);
    painter.galley(at, title, Color32::WHITE);
    painter.galley(at + vec2(across, 0.0), text, Color32::WHITE);
    painter.galley(at + vec2(0.0, row), hint, Color32::WHITE);
    let close = Rect::from_min_size(pos2(r.max.x - 20.0, at.y + (row - 12.0) / 2.0), Vec2::splat(12.0));
    let hot = mouse.is_some_and(|p| close.contains(p));
    painter.rect_filled(close, 0.0, Color32::from_gray(if hot { 70 } else { 40 }));
    let (x, pen) = (close.shrink(3.5), Stroke::new(1.2, Color32::from_gray(if hot { 230 } else { 140 })));
    painter.line_segment([x.left_top(), x.right_bottom()], pen);
    painter.line_segment([x.right_top(), x.left_bottom()], pen);
    close
}

/// The segment on the screen from `a` to `b`, cut at the eye's plane; none
/// when all of it is behind.
fn segment(rect: Rect, cam: &Camera, a: [f64; 3], b: [f64; 3]) -> Option<[Pos2; 2]> {
    let (f, s, u) = cam.basis();
    let t = (cam.fov_y.to_radians() / 2.0).tan();
    // Across, up and ahead of the eye.
    let eye = |p: [f64; 3]| {
        let d: [f32; 3] = std::array::from_fn(|k| (p[k] - f64::from(cam.pos[k])) as f32);
        [s, u, f].map(|v| d[0] * v[0] + d[1] * v[1] + d[2] * v[2])
    };
    let (mut a, mut b) = (eye(a), eye(b));
    if a[2] < NEAR && b[2] < NEAR {
        return None;
    }
    let cut = |from: [f32; 3], to: [f32; 3]| {
        let k = (NEAR - from[2]) / (to[2] - from[2]);
        std::array::from_fn(|i| from[i] + (to[i] - from[i]) * k)
    };
    if a[2] < NEAR {
        a = cut(a, b);
    } else if b[2] < NEAR {
        b = cut(b, a);
    }
    let at = |p: [f32; 3]| {
        let k = rect.height() * 0.5 / (p[2].max(NEAR) * t);
        rect.center() + vec2(p[0] * k, -p[1] * k)
    };
    let (a, b) = (at(a), at(b));
    // Only what is near the view: a cut end is far, far away.
    clip(rect.expand(100.0), a, b).map(|(a, b)| [a, b])
}

/// The part of the line that is in `r` (Liang and Barsky).
fn clip(r: Rect, a: Pos2, b: Pos2) -> Option<(Pos2, Pos2)> {
    let d = b - a;
    let (mut from, mut to) = (0.0f32, 1.0f32);
    for (p, q) in [(-d.x, a.x - r.min.x), (d.x, r.max.x - a.x), (-d.y, a.y - r.min.y), (d.y, r.max.y - a.y)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else if p < 0.0 {
            from = from.max(q / p);
        } else {
            to = to.min(q / p);
        }
    }
    (from <= to).then(|| (a + d * from, a + d * to))
}

/// `IOLinkOverlay.paint`.
fn draw_wires(painter: &Painter, rect: Rect, cam: &Camera, wires: &[([f64; 3], [f64; 3], bool, String)], seconds: f32) {
    let shadow = Color32::from_black_alpha(170);
    let run = (seconds * SCROLL) % (2.0 * DASH);
    // One label to a line, however many wires share it.
    let mut labels: Vec<([Pos2; 2], Color32, Vec<&str>)> = Vec::new();
    for (from, to, out, text) in wires {
        let Some([a, b]) = segment(rect, cam, *from, *to) else { continue };
        let colour = if *out { OUT } else { IN };
        painter.line_segment([a, b], Stroke::new(PEN + 3.0, shadow));
        let (d, long) = ((b - a).normalized(), (b - a).length());
        let mut at = run - 2.0 * DASH;
        while at < long {
            let (p, q) = (at.max(0.0), (at + DASH).min(long));
            if q > p {
                painter.line_segment([a + d * p, a + d * q], Stroke::new(PEN, colour));
            }
            at += 2.0 * DASH;
        }
        if long >= 24.0 {
            // An arrowhead short of the end, and a dot at the start.
            let (tip, side) = (b - d * 10.0, vec2(-d.y, d.x) * 6.6);
            let back = tip - d * 11.0;
            painter.add(Shape::convex_polygon(vec![tip, back + side, back - side], colour, Stroke::new(1.5, shadow)));
            painter.circle(a, 4.0, colour, Stroke::new(1.5, shadow));
        }
        let near = |p: Pos2, q: Pos2| p.round() == q.round();
        match labels.iter_mut().find(|l| near(l.0[0], a) && near(l.0[1], b)) {
            Some(l) => l.2.push(text),
            None => labels.push(([a, b], colour, vec![text])),
        }
    }
    let font = FontId::proportional(15.0);
    for ([a, b], colour, texts) in labels {
        let light = Color32::from_rgb(
            (f32::from(colour.r()) * 1.3) as u8,
            (f32::from(colour.g()) * 1.3) as u8,
            (f32::from(colour.b()) * 1.3) as u8,
        );
        let lines = painter.layout_no_wrap(texts.join("\n"), font.clone(), light);
        let r = Align2::CENTER_CENTER.anchor_size(a + (b - a) * 0.5, lines.size() + vec2(10.0, 5.0));
        painter.rect(r, 0.0, Color32::from_rgba_unmultiplied(10, 12, 16, 200), Stroke::new(1.0, colour), egui::StrokeKind::Inside);
        painter.galley(r.min + vec2(5.0, 2.5), lines, light);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wire_behind_the_eye_is_cut_at_it() {
        let rect = Rect::from_min_size(pos2(0.0, 0.0), vec2(200.0, 100.0));
        let cam = Camera { pos: [0.0; 3], yaw: 0.0, pitch: 0.0, fov_y: 90.0, near: 0.1, view: None, clip: None };
        let (f, s, _) = cam.basis();
        let at = |ahead: f64, across: f64| std::array::from_fn(|k| f64::from(f[k]) * ahead + f64::from(s[k]) * across);
        let [a, b] = segment(rect, &cam, at(100.0, 0.0), at(200.0, 0.0)).unwrap();
        assert!(a.distance(rect.center()) < 0.01 && b.distance(rect.center()) < 0.01);
        assert_eq!(segment(rect, &cam, at(-1.0, 0.0), at(-5.0, 3.0)), None);
        // From behind on the right to straight ahead: it comes in from the right.
        let [a, b] = segment(rect, &cam, at(-100.0, 100.0), at(100.0, 0.0)).unwrap();
        assert!(a.x > 200.0 && b.distance(rect.center()) < 0.01, "{a:?} {b:?}");
    }
}

//! The System Monitor over the 3D view (F3, Debug > Sysmon;
//! `engine/sysmon.py`): the frame-time graph under its title bar, and
//! opened out, what is in the map and how much of it is on the GPU. Closed,
//! it costs nothing.

use super::App;
use crate::qt;
use egui::{pos2, vec2, Align2, Color32, Pos2, Rect, Sense, Stroke, Ui};
use fio_app::sysmon::{rate, FrameTimes};
use std::time::Instant;

const WIDTH: f32 = 360.0;
const HEADER: f32 = 23.0;
const GRAPH: egui::Vec2 = vec2(351.0, 45.0);
const GAP: f32 = 4.0;
const LINE: f32 = 18.0;
const MARGIN: f32 = 9.0;
/// How often the counts are read again, seconds.
const COUNT_EVERY: f64 = 1.0;

pub(crate) struct SysMon {
    pub on: bool,
    wide: bool,
    /// From the 3D view's corner.
    at: egui::Vec2,
    grab: Option<egui::Vec2>,
    times: FrameTimes,
    epoch: Instant,
    counts: Vec<(String, Color32)>,
    counted: Option<f64>,
    /// Play's ticks when last looked at, and how many a second since.
    ticks: Option<(f64, u64)>,
    tps: f64,
}

impl Default for SysMon {
    fn default() -> Self {
        SysMon {
            on: false,
            wide: false,
            at: vec2(20.0, 20.0),
            grab: None,
            times: FrameTimes::default(),
            epoch: Instant::now(),
            counts: Vec::new(),
            counted: None,
            ticks: None,
            tps: 0.0,
        }
    }
}

impl App {
    pub(crate) fn toggle_sysmon(&mut self) {
        let m = &mut self.ui.sysmon;
        m.on = !m.on;
        (m.times, m.counted, m.ticks) = Default::default();
    }

    fn sysmon_counts(&mut self, now: f64) {
        let ticks = self.hud.map(|(_, n)| (now, n));
        let mb = self.scene.pools.stats().iter().map(|p| p.2).sum::<usize>() as f64 / 1048576.0;
        let tris = self.scene.triangles().len() / 3;
        let views = self.ui.views_drawn;
        let w = (!self.owner.away()).then_some(&self.ed.world);
        let m = &mut self.ui.sysmon;
        m.tps = match (m.ticks, ticks) {
            (Some(a), Some(b)) => rate(a, b).unwrap_or(0.0),
            _ => 0.0,
        };
        (m.ticks, m.counted) = (ticks, Some(now));
        let q = qt::p();
        // The World is away while Play ticks: its counts stay as last read.
        let (things, brushes) = match w {
            Some(w) => (format!("Things:   {}", w.things.len()), format!("Brushes:  {}", w.brushes.len())),
            None => match &m.counts[..] {
                [_, a, b, ..] => (a.0.clone(), b.0.clone()),
                _ => ("Things:   ...".into(), "Brushes:  ...".into()),
            },
        };
        m.counts = vec![
            (format!("Scene:    {mb:.1} MB on the GPU"), Color32::from_rgb(255, 200, 100)),
            (things, q.text),
            (brushes, q.text),
            (format!("Tris:     {tris}"), q.text),
            (format!("Views:    {views} drawn last frame"), q.text),
            (format!("TPS:      {:.1}", m.tps), q.text),
        ];
    }

    /// Over the 3D view `view`.
    pub(crate) fn sysmon_overlay(&mut self, ui: &mut Ui, view: Rect) {
        if !self.ui.sysmon.on {
            return;
        }
        let now = self.ui.sysmon.epoch.elapsed().as_secs_f64();
        self.ui.sysmon.times.frame(now);
        if self.ui.sysmon.wide && self.ui.sysmon.counted.is_none_or(|t| now - t >= COUNT_EVERY) {
            self.sysmon_counts(now);
        }
        let header = self.ui.settings.colours.header;
        let playing = self.playing();
        let m = &mut self.ui.sysmon;
        let q = qt::p();
        let small = HEADER + GAP + GRAPH.y + GAP + 1.0;
        let h = if m.wide { small + LINE * 7.0 + MARGIN } else { small };
        // Always wholly in the view, however it was made smaller.
        let room = (view.size() - vec2(WIDTH, h) - vec2(5.0, 5.0)).max(vec2(5.0, 5.0));
        m.at = m.at.clamp(vec2(5.0, 5.0), room);
        let r = Rect::from_min_size(view.min + m.at, vec2(WIDTH, h));
        let id = ui.scope_id().with("sysmon");
        let p = ui.painter_at(view);
        p.rect_filled(r, 0.0, Color32::from_rgba_unmultiplied(20, 20, 25, 235));
        let bar = Rect::from_min_size(r.min, vec2(WIDTH, HEADER));
        p.rect_filled(bar, 0.0, Color32::from_rgb(header[0], header[1], header[2]));
        let f = qt::font(ui);
        p.text(bar.left_center() + vec2(MARGIN, 0.0), Align2::LEFT_CENTER, "SysMon [F3]", f.clone(), Color32::WHITE);
        let cell = |k: f32| Rect::from_min_size(pos2(r.max.x - HEADER * k, r.min.y), vec2(HEADER, HEADER));
        let (fold, close) = (cell(2.0).center(), cell(1.0).center());
        let s = Stroke::new(1.5, Color32::WHITE);
        for d in [vec2(4.0, 4.0), vec2(4.0, -4.0)] {
            p.line_segment([close - d, close + d], s);
        }
        let points: [Pos2; 3] = if m.wide {
            [fold + vec2(-5.0, -3.0), fold + vec2(5.0, -3.0), fold + vec2(0.0, 4.0)]
        } else {
            [fold + vec2(-3.0, -5.0), fold + vec2(4.0, 0.0), fold + vec2(-3.0, 5.0)]
        };
        p.add(egui::Shape::convex_polygon(points.to_vec(), Color32::WHITE, Stroke::NONE));

        let g = Rect::from_min_size(pos2(r.center().x - GRAPH.x / 2.0, bar.max.y + GAP), GRAPH);
        p.rect_filled(g, 0.0, Color32::from_rgba_unmultiplied(10, 10, 15, 200));
        let heights = m.times.graph();
        if heights.len() > 1 {
            let step = g.width() / (heights.len() - 1) as f32;
            let line: Vec<Pos2> =
                heights.iter().enumerate().map(|(i, h)| pos2(g.min.x + i as f32 * step, g.max.y - h * g.height())).collect();
            let mut under = egui::Mesh::default();
            let green = Color32::from_rgba_unmultiplied(100, 200, 100, 40);
            for (i, at) in line.iter().enumerate() {
                under.colored_vertex(*at, green);
                under.colored_vertex(pos2(at.x, g.max.y), green);
                if i > 0 {
                    let k = 2 * i as u32;
                    under.add_triangle(k - 2, k - 1, k);
                    under.add_triangle(k - 1, k, k + 1);
                }
            }
            p.add(egui::Shape::mesh(under));
            p.add(egui::Shape::line(line, Stroke::new(1.0, Color32::from_rgb(100, 255, 100))));
        }
        let (ms, fps) = m.times.shown();
        if m.wide {
            let mut y = g.max.y + 5.0;
            let mut say = |text: &str, c: Color32| {
                p.text(pos2(r.min.x + MARGIN, y), Align2::LEFT_TOP, text, f.clone(), c);
                y += LINE;
            };
            say(&format!("Frame: {ms:.1}ms  FPS: {fps:.0}"), Color32::WHITE);
            for (text, c) in &m.counts {
                say(text, *c);
            }
        } else {
            let at = g.left_bottom() + vec2(6.0, -3.0);
            let text = format!("Frame time: {ms:.1} ms");
            p.text(at + vec2(1.0, 1.0), Align2::LEFT_BOTTOM, &text, f.clone(), Color32::from_black_alpha(200));
            p.text(at, Align2::LEFT_BOTTOM, text, f, Color32::WHITE);
        }
        p.rect_stroke(r, 0.0, Stroke::new(1.0, q.border), egui::StrokeKind::Inside);
        // In Play the mouse is the game's.
        if playing {
            m.grab = None;
            return;
        }
        ui.interact(r, id.with("panel"), Sense::click_and_drag());
        let title = ui.interact(bar, id.with("title"), Sense::click_and_drag());
        if title.drag_started() {
            m.grab = title.interact_pointer_pos().map(|at| at - r.min);
        }
        if let Some((grab, at)) = m.grab.zip(title.interact_pointer_pos()) {
            m.at = at - grab - view.min;
        }
        if title.drag_stopped() {
            m.grab = None;
        }
        if ui.interact(cell(2.0), id.with("fold"), Sense::click()).clicked() {
            m.wide = !m.wide;
            m.counted = None;
        }
        if ui.interact(cell(1.0), id.with("close"), Sense::click()).clicked() {
            m.on = false;
        }
    }
}

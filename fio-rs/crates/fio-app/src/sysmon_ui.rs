//! The System Monitor over the 3D view (F3 in the editor and in Play, Debug
//! > Sysmon, `[Display] always_show_sysmon`): `engine/sysmon.py`'s panel,
//! moved by its title bar, opened and closed by its arrow. Hidden or closed
//! it measures nothing; opened it measures five frames a second (sysmon.rs),
//! and asks for no frame of its own but to show the last picture's figures.

use crate::gfx::Gfx;
use crate::hud_text::{self, Face, Font};
use crate::App;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Painter, Rect, Sense, Stroke, StrokeKind};
use fio_app::sysmon::{self, height, Monitor, GAP, GRAPH, HEADER, LINE, MARGIN, POINTS, WIDTH};
use std::time::Duration;

#[derive(Default)]
pub(crate) struct SysMon {
    pub(crate) on: bool,
    expanded: bool,
    /// Its place in the view, once it was moved.
    at: Option<[f32; 2]>,
    pub(crate) monitor: Monitor,
    /// Debug > Debug Tables is open, which shows some of the figures too.
    tables: bool,
    /// The brushes and things of the World, as it was last synced.
    world: [usize; 2],
    /// The driver's API says how much GPU memory there is in use.
    pub(crate) memory: bool,
}

/// The room of the names, left of the figures.
const NAMES: f32 = 52.0;

impl SysMon {
    /// At launch, and as it is set: `[Display] always_show_sysmon` shows it opened.
    pub(crate) fn from_ini(ini: &str) -> SysMon {
        let on = crate::hud::ini_bool(ini, "Display", "always_show_sysmon", false);
        SysMon {
            on,
            expanded: on,
            ..Default::default()
        }
    }

    /// Whether there is anything to be measured for.
    fn open(&self) -> bool {
        (self.on && self.expanded) || self.tables
    }

    /// The FPS that the opened panel shows, for the FPS counter to say the same.
    fn fps(&self) -> Option<f64> {
        let shown = self.monitor.shown().filter(|_| self.open());
        shown.and_then(|c| c.fps)
    }
}

impl App {
    /// F3 (`toggle_system_monitor`). In Play the mouse stays the game's
    /// (Python frees the cursor over a panel that takes no clicks there).
    pub(crate) fn toggle_sysmon(&mut self) {
        self.sysmon.on = !self.sysmon.on;
        self.sysmon.monitor.anew();
        self.request_redraw();
    }

    /// The World is home, as the next frame shows it: how long its stores
    /// are, and whether it is the one the figures shown are of.
    pub(crate) fn count_for_sysmon(&mut self) {
        let tables = std::mem::replace(&mut self.sysmon.tables, self.ui.show_tables);
        if !self.sysmon.open() {
            return;
        }
        if self.sysmon.tables && !tables {
            self.sysmon.monitor.anew();
        }
        let w = &self.ed.world;
        // (As `upload_scene` has it.)
        let renderer = match self.renderer {
            _ if !self.ui.hd_preview && self.session.is_none() => 0,
            r => 1 + r as u8,
        };
        let of = (
            w.brush_journal.uid(),
            self.playing(),
            self.world_paused(),
            renderer,
        );
        self.sysmon.monitor.of(of);
        self.sysmon.world = [w.brushes.len(), w.things.len()];
    }

    /// A frame is about to go to the renderer: is it measured?
    pub(crate) fn ask_figures(&mut self, g: &mut Gfx) {
        if !self.sysmon.open() {
            return;
        }
        let (now, world) = (self.tools.epoch.elapsed().as_secs_f64(), self.sysmon.world);
        if let Some(frame) = self.sysmon.monitor.ask(now, world) {
            // (One that is on its way still is of something that is no more.)
            g.figures.drop_reading();
            g.figures.ask(frame, &self.scene.pools.brush_chunks);
        }
    }

    /// The renderer is home; the frame it had was `presented`, or not. What
    /// the card has done by now is taken.
    pub(crate) fn figures_home(&mut self, presented: bool) {
        self.play_hud.fps = self.tools.stats.fps_shown();
        let (Some(g), true) = (self.gfx.as_mut(), self.sysmon.open()) else {
            return;
        };
        let (m, stats) = (&mut self.sysmon.monitor, &self.tools.stats);
        if presented {
            m.presented(g.views_drawn_last > 0, stats.fps(), stats.tps());
        } else if m.refused() {
            g.figures.drop_asked();
        }
        if let Some(f) = g.figures.read(&g.device) {
            m.arrived(f.frame, f.drawn, f.memory);
        }
        if let Some(fps) = self.sysmon.fps() {
            self.play_hud.fps = Some(fps);
        }
    }

    /// When the opened panel wants a frame though nothing else does.
    pub(crate) fn sysmon_wait(&self) -> Duration {
        let now = self.tools.epoch.elapsed().as_secs_f64();
        let wait = self.sysmon.monitor.wait(now);
        wait.filter(|_| self.sysmon.open())
            .map_or(Duration::MAX, Duration::from_secs_f64)
    }

    /// The panel over the view's `rect`; in the editor it takes the mouse.
    pub(crate) fn draw_sysmon(&mut self, ui: &mut egui::Ui, rect: Rect) {
        if !self.sysmon.on {
            return;
        }
        let playing = self.playing();
        let [r, g, b] = self.ui.settings.colours.header;
        let header = Color32::from_rgb(r, g, b);
        let m = &mut self.sysmon;
        let high = height(if m.expanded { 1 + m.lines().len() } else { 0 });
        // Within the view, which may have shrunk since.
        let clamp = |[x, y]: [f32; 2]| {
            [
                x.min(rect.width() - WIDTH - 5.0).max(5.0),
                y.min(rect.height() - high - 5.0).max(5.0),
            ]
        };
        let [x, y] = clamp(m.at.unwrap_or([10.0, 10.0]));
        let panel = Rect::from_min_size(rect.min + vec2(x, y), vec2(WIDTH, high));
        if !playing {
            let id = ui.scope_id().with("sysmon");
            // Clicks land on the panel, not on the view under it.
            ui.interact(panel, id, Sense::click_and_drag());
            let head = Rect::from_min_size(panel.min, vec2(WIDTH, HEADER));
            let button = |k: f32| {
                Rect::from_min_size(
                    pos2(panel.max.x - k * HEADER, panel.min.y),
                    vec2(HEADER, HEADER),
                )
            };
            let drag = ui.interact(head, id.with("title"), Sense::drag());
            if drag.dragged() {
                let d = drag.drag_delta();
                m.at = Some(clamp([x + d.x, y + d.y]));
            }
            let arrow = ui.interact(button(2.0), id.with("arrow"), Sense::click());
            if arrow.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                m.expanded = !m.expanded;
                m.monitor.anew();
            }
            let close = ui.interact(button(1.0), id.with("close"), Sense::click());
            if close.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                m.on = false;
                return;
            }
        }
        let times = self.tools.stats.times(POINTS);
        m.paint(
            &ui.painter_at(rect),
            panel,
            header,
            times,
            self.play_hud.fps,
        );
        m.monitor.painted();
    }
}

impl SysMon {
    fn lines(&self) -> Vec<(&'static str, String)> {
        sysmon::lines(self.monitor.shown(), self.memory)
    }

    fn paint(
        &self,
        p: &Painter,
        panel: Rect,
        header: Color32,
        times: impl Iterator<Item = f64>,
        fps: Option<f64>,
    ) {
        let rgb = Color32::from_rgb;
        let edge = Stroke::new(1.0, rgb(80, 80, 90));
        let font = Font::pt(Face::Ui, 8.0);
        let text = |x: f32, y: f32, s: &str, c: Color32| hud_text::text_at(p, x, y, s, font, c);
        p.rect_filled(panel, 0.0, Color32::from_rgba_unmultiplied(20, 20, 25, 235));
        let head = Rect::from_min_size(panel.min, vec2(WIDTH, HEADER));
        p.rect_filled(head, 0.0, header);
        p.hline(panel.x_range(), head.max.y, edge);
        p.rect_stroke(panel, 0.0, edge, StrokeKind::Inside);
        let mid = |x: f32, a: Align2, s: &str| {
            p.text(pos2(x, head.center().y), a, s, font.id(), Color32::WHITE);
        };
        mid(panel.min.x + MARGIN, Align2::LEFT_CENTER, "SysMon (F3)");
        // (A shape: the font has no such letters.)
        let arrow = pos2(panel.max.x - 1.5 * HEADER, head.center().y);
        let points = [[-2.5f32, -4.0f32], [4.0, 0.0], [-2.5, 4.0]].map(|[a, b]| {
            arrow
                + if self.expanded {
                    vec2(-b, a)
                } else {
                    vec2(a, b)
                }
        });
        p.add(egui::Shape::convex_polygon(
            points.to_vec(),
            Color32::WHITE,
            Stroke::NONE,
        ));
        crate::tool_icons::cross(
            p,
            Rect::from_center_size(
                pos2(panel.max.x - 0.5 * HEADER, head.center().y),
                vec2(8.0, 8.0),
            ),
            Color32::WHITE,
        );

        let at = pos2(
            panel.min.x + ((WIDTH - GRAPH[0]) / 2.0).floor(),
            head.max.y + GAP,
        );
        let graph = Rect::from_min_size(at, GRAPH.into());
        p.rect_filled(graph, 0.0, Color32::from_rgba_unmultiplied(10, 10, 15, 200));
        p.rect_stroke(graph, 0.0, edge, StrokeKind::Inside);
        let line: Vec<_> = sysmon::graph(times)
            .iter()
            .map(|v| at + vec2(v[0], v[1]))
            .collect();
        let fill = Color32::from_rgba_unmultiplied(100, 200, 100, 40);
        for w in line.windows(2) {
            let foot = |q: egui::Pos2| pos2(q.x, graph.max.y);
            let quad = vec![w[0], w[1], foot(w[1]), foot(w[0])];
            p.add(egui::Shape::convex_polygon(quad, fill, Stroke::NONE));
        }
        p.add(egui::Shape::line(
            line,
            Stroke::new(1.0, rgb(100, 255, 100)),
        ));

        let white = Color32::WHITE;
        let ms = |fps: Option<f64>| sysmon::said(fps.map(|n| 1000.0 / n), 1, "ms");
        if !self.expanded {
            let at = pos2(at.x + 4.0, graph.max.y - 5.0);
            hud_text::shadowed(
                p,
                at,
                1.0,
                &ms(fps),
                font,
                Color32::from_black_alpha(200),
                white,
            );
            return;
        }
        let x = panel.min.x + MARGIN;
        let y = |line: usize| graph.max.y + GAP + (line + 1) as f32 * LINE - 3.0;
        let shown = self.monitor.shown();
        let fps = shown.and_then(|c| c.fps);
        text(x, y(0), &ms(fps), white);
        text(x + NAMES, y(0), &sysmon::said(fps, 0, "FPS"), white);
        let tps = sysmon::said(shown.and_then(|c| c.tps), 0, "TPS");
        text(
            panel.max.x - MARGIN - hud_text::advance(p, font, &tps),
            y(0),
            &tps,
            white,
        );
        for (k, (name, value)) in self.lines().iter().enumerate() {
            text(x, y(k + 1), name, rgb(150, 156, 168));
            text(x + NAMES, y(k + 1), value, rgb(220, 220, 220));
        }
    }
}

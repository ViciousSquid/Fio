//! The System Monitor over the 3D view (F3 in the editor and in Play, Debug
//! > Sysmon, `[Display] always_show_sysmon`): `engine/sysmon.py`'s panel,
//! moved by its title bar, opened and closed by its arrow. Hidden it costs
//! nothing; shown it asks for no frame of its own.

use crate::hud_text::{self, Face, Font};
use crate::App;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Painter, Rect, Sense, Stroke, StrokeKind};
use fio_app::sysmon::{height, Counts, Frames, GAP, GRAPH, HEADER, LINE, MARGIN, WIDTH};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct SysMon {
    pub(crate) on: bool,
    expanded: bool,
    /// Its place in the view, once it was moved.
    at: Option<[f32; 2]>,
    pub(crate) frames: Frames,
    counts: Counts,
    /// The terrains' triangles, and those in view.
    ground: [usize; 2],
    counted: Option<Instant>,
    /// The simulation's tick when it was last counted.
    tick: Option<(Instant, u64)>,
}

/// `CACHE_INTERVAL_SEC`.
const COUNT: Duration = Duration::from_secs(1);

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

    fn stale(&self) -> bool {
        self.on && self.expanded && self.counted.is_none_or(|t| t.elapsed() >= COUNT)
    }
}

impl App {
    /// F3 (`toggle_system_monitor`). In Play the mouse stays the game's
    /// (Python frees the cursor over a panel that takes no clicks there).
    pub(crate) fn toggle_sysmon(&mut self) {
        self.sysmon.on = !self.sysmon.on;
        // (Not the time it was shut as one long frame.)
        self.sysmon.frames = Default::default();
        self.request_redraw();
    }

    /// What the opened panel lists of the World, where it is home.
    pub(crate) fn count_for_sysmon(&mut self) {
        if !self.sysmon.stale() {
            return;
        }
        let now = Instant::now();
        let tick = self.session.as_ref().map(|s| s.ticks);
        let seconds = self
            .sysmon
            .tick
            .map_or(0.0, |(t, _)| (now - t).as_secs_f64());
        let tps = match (self.sysmon.tick, tick) {
            (Some((_, before)), Some(n)) if seconds > 0.0 => {
                n.saturating_sub(before) as f64 / seconds
            }
            _ => 0.0,
        };
        let cam = self.play_cam.filter(|_| self.playing()).unwrap_or(self.cam);
        let aspect = self.ui.view3d.map_or(1.0, |r| r.width() / r.height());
        let far = self.ui.view_distance.far_plane() as f32;
        let planes = fio_app::cull::planes_of(&cam.view_proj(aspect, far));
        let eye = [cam.pos[0], cam.pos[1], cam.pos[2], far];
        let brushes = &self.ed.world.brushes;
        let seen = (0..brushes.len()).filter(|&r| {
            self.ed
                .bounds
                .bounds(brushes.handle(r))
                .is_some_and(|(lo, hi)| {
                    let [a, b] = [lo, hi].map(|v| v.map(|x| x as f32));
                    let row = [a[0], a[1], a[2], 1.0, b[0], b[1], b[2], 0.0];
                    fio_app::cull::visible(&row, &planes, eye)
                })
        });
        let seen = seen.count();
        let ground = &self.scene.terrain.ground;
        let (mut all, mut shown) = (0, 0);
        for (i, t) in ground.tables.iter().enumerate() {
            let tris = |c: &fio_sim::terrain::table::Chunk| {
                let sheet = c.grid.as_ref().map_or(0, |_| 2 * (c.res * c.res) as usize);
                sheet + c.blocks.as_ref().map_or(0, |b| b.data.len() / 3)
            };
            all += t.chunks.values().map(tris).sum::<usize>();
            shown += self.terrain_stats(&cam, i).2;
        }
        let m = &mut self.sysmon;
        m.ground = [all, shown];
        m.counts.brushes = [brushes.len(), seen];
        m.counts.things = self.ed.world.things.len();
        m.counts.tps = tps;
        m.tick = tick.map(|n| (now, n));
        m.counted = Some(now);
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
        let high = height(if m.expanded {
            1 + m.counts.lines().len()
        } else {
            0
        });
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
                m.counted = None;
            }
            let close = ui.interact(button(1.0), id.with("close"), Sense::click());
            if close.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                m.on = false;
                return;
            }
        }
        m.paint(&ui.painter_at(rect), panel, header);
    }
}

impl SysMon {
    fn paint(&self, p: &Painter, panel: Rect, header: Color32) {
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
        let line: Vec<_> = self
            .frames
            .graph()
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

        let [ms, fps] = self.frames.shown;
        let white = Color32::WHITE;
        if !self.expanded {
            let at = pos2(at.x + 4.0, graph.max.y - 5.0);
            hud_text::shadowed(
                p,
                at,
                1.0,
                &format!("{ms:.1} ms"),
                font,
                Color32::from_black_alpha(200),
                white,
            );
            return;
        }
        let x = panel.min.x + MARGIN;
        let y = |line: usize| graph.max.y + GAP + (line + 1) as f32 * LINE - 3.0;
        text(x, y(0), &format!("{ms:.1} ms"), white);
        text(x + NAMES, y(0), &format!("{fps:.0} FPS"), white);
        let tps = format!("{:.0} TPS", self.counts.tps);
        text(
            panel.max.x - MARGIN - hud_text::advance(p, font, &tps),
            y(0),
            &tps,
            white,
        );
        for (k, (name, value)) in self.counts.lines().iter().enumerate() {
            text(x, y(k + 1), name, rgb(150, 156, 168));
            text(x + NAMES, y(k + 1), value, rgb(220, 220, 220));
        }
    }

    /// What the renderer knows, taken when it is home with the counts.
    pub(crate) fn ask_renderer(&mut self, g: &crate::gfx::Gfx, cam: &crate::gfx::Camera) {
        let just = self
            .counted
            .is_some_and(|t| t.elapsed() < Duration::from_millis(500));
        if self.on && self.expanded && just {
            let (tris, memory) = g.sysmon_figures(cam);
            self.counts.tris = [0, 1].map(|k| tris[k] + self.ground[k]);
            self.counts.memory = memory;
            self.counts.passes = g.view_work.passes;
        }
    }
}

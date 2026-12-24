//! The System Monitor over the 3D view (F3 in the editor and in Play, Debug
//! > Sysmon, `[Display] always_show_sysmon`): `engine/sysmon.py`'s panel,
//! moved by its title bar, opened and closed by its arrow. Hidden or closed
//! it measures nothing; opened it measures five frames a second (sysmon.rs),
//! and asks for no frame of its own but to show the last picture's figures.

use crate::gfx::Gfx;
use crate::hud_text::{self, Face, Font};
use crate::App;
use egui::{pos2, vec2, Align2, Color32, CursorIcon, Painter, Rect, Sense, Stroke, StrokeKind};
use fio_app::gpu_memory::Source;
use fio_app::sysmon::{
    self, height, Line, Monitor, World, GAP, GRAPH, HEADER, LINE, MARGIN, POINTS, WIDTH,
};
use fio_world::kind::Kind;
use std::time::Duration;

#[derive(Default)]
pub(crate) struct SysMon {
    pub(crate) on: bool,
    pub(crate) expanded: bool,
    /// Its place in the view, once it was moved.
    at: Option<[f32; 2]>,
    pub(crate) monitor: Monitor,
    /// Debug > Debug Tables is open, which shows some of the figures too.
    tables: bool,
    /// What the World has, as it was last synced.
    pub(crate) world: World,
    /// Who tells how much GPU memory is in use.
    pub(crate) memory: Source,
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
        let was = std::mem::replace(&mut self.sysmon.tables, self.ui.show_tables);
        if !self.sysmon.open() {
            return;
        }
        if self.sysmon.tables && !was {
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
        // (The lists by kind know how many each has.)
        let lights = [Kind::Light, Kind::LightVolume].map(|k| w.things.count_of(k));
        let lights = lights.iter().sum();
        let textures = self.scene.textures.as_ref().map_or([0; 2], |t| t.held());
        self.sysmon.world = World {
            brushes: w.brushes.len(),
            things: w.things.len() - lights,
            lights,
            textures: textures.iter().sum(),
        };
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

    /// Whether the FPS counter is over the 3D view, as it is drawn now: the
    /// panel then says no FPS.
    pub(crate) fn fps_counter_shows(&self) -> bool {
        self.play_hud.look.show_fps && (!self.playing() || self.play_cam.is_some())
    }

    /// The panel over the view's `rect`; in the editor it takes the mouse.
    pub(crate) fn draw_sysmon(&mut self, ui: &mut egui::Ui, rect: Rect) {
        if !self.sysmon.on {
            return;
        }
        let playing = self.playing();
        let counter = self.fps_counter_shows();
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
            counter,
        );
        m.monitor.painted();
        if m.expanded && !playing {
            for (k, line) in m.lines().iter().enumerate() {
                let foot = under_graph(panel) + (k + 1) as f32 * LINE;
                let row = Rect::from_min_size(pos2(panel.min.x, foot), vec2(WIDTH, LINE));
                let id = ui.scope_id().with(("sysmon line", k));
                ui.interact(row, id, Sense::hover()).on_hover_text(line.tip);
            }
        }
        // Moved over the counter, the panel does not hide it.
        if counter && crate::hud::fps_box(rect).intersects(panel) {
            self.play_hud.edit_fps(&ui.painter_at(rect), rect);
        }
    }
}

/// Where the lines begin.
fn under_graph(panel: Rect) -> f32 {
    panel.min.y + HEADER + GAP + GRAPH[1] + GAP
}

impl SysMon {
    fn lines(&self) -> Vec<Line> {
        sysmon::lines(self.monitor.shown(), self.memory)
    }

    fn paint(
        &self,
        p: &Painter,
        panel: Rect,
        header: Color32,
        times: impl Iterator<Item = f64>,
        fps: Option<f64>,
        counter: bool,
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
        let y = |line: usize| under_graph(panel) + (line + 1) as f32 * LINE - 3.0;
        let shown = self.monitor.shown();
        let fps = shown.and_then(|c| c.fps);
        text(x, y(0), &ms(fps), white);
        // Never in two places.
        if !counter {
            text(x + NAMES, y(0), &sysmon::said(fps, 0, "FPS"), white);
        }
        let tps = sysmon::said(shown.and_then(|c| c.tps), 0, "TPS");
        text(
            panel.max.x - MARGIN - hud_text::advance(p, font, &tps),
            y(0),
            &tps,
            white,
        );
        for (k, line) in self.lines().iter().enumerate() {
            text(x, y(k + 1), line.name, rgb(150, 156, 168));
            text(x + NAMES, y(k + 1), &line.value, rgb(220, 220, 220));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(tag: &str) -> App {
        let root = std::env::temp_dir().join(format!("fio-sysmon-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(root.join("maps")).unwrap();
        let file = root.join("maps/m.json");
        let map = r#"{"version": 5, "brushes": [], "things": [{"type": "playerstart", "pos": [0, 0, 0], "properties": {"type": "playerstart", "name": "p", "id": "p"}}]}"#;
        std::fs::write(&file, map).unwrap();
        let registry = fio_editor::default_registry(Some(&fio_sim::assets::default_project_root()));
        let ed = fio_editor::Editor::open(&file, registry, crate::new_context()).unwrap();
        crate::headless_app(ed, root)
    }

    /// Every text of a frame of the whole window.
    fn texts(a: &mut App, ctx: &egui::Context) -> Vec<String> {
        texts_at(a, ctx, 0.0, None)
    }

    /// At `time`, the mouse moved to a place.
    fn texts_at(
        a: &mut App,
        ctx: &egui::Context,
        time: f64,
        mouse: Option<egui::Pos2>,
    ) -> Vec<String> {
        let input = egui::RawInput {
            time: Some(time),
            events: mouse.map(egui::Event::PointerMoved).into_iter().collect(),
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0))),
            ..Default::default()
        };
        a.sync_scene();
        let mut out = ctx.run_ui(input, |ui| a.draw_ui(ui));
        out.textures_delta.clear();
        a.sim_home();
        fn read(s: &egui::Shape, to: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) => to.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| read(s, to)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        out.shapes.iter().for_each(|s| read(&s.shape, &mut found));
        found
    }

    /// `[by the 3D view's counter, in the panel]`: how often the FPS is said.
    fn said(a: &mut App, ctx: &egui::Context) -> [usize; 2] {
        let all = texts(a, ctx);
        let n = |f: &dyn Fn(&str) -> bool| all.iter().filter(|t| f(t)).count();
        [n(&|t| t.starts_with("FPS: ")), n(&|t| t.ends_with(" FPS"))]
    }

    #[test]
    fn the_fps_is_said_in_one_place() {
        let mut a = app("fps");
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &fio_sim::assets::default_project_root(), 9.0);
        a.egui_ctx = ctx.clone();
        a.sysmon.expanded = true;
        // (The first frame places the views.)
        texts(&mut a, &ctx);
        for playing in [false, true] {
            if playing {
                a.toggle_play();
                assert!(a.playing());
            }
            for camera in [true, false] {
                if playing {
                    // Before Play's first tick is home there is no camera,
                    // and then no counter.
                    let cam = a.cam;
                    a.play_cam = camera.then_some(cam);
                }
                let there = !playing || camera;
                for (counter, panel) in [(false, true), (true, true), (true, false), (false, false)]
                {
                    a.play_hud.look.show_fps = counter;
                    a.sysmon.on = panel;
                    let by_counter = counter && there;
                    let want = [by_counter, panel && !by_counter].map(usize::from);
                    let what = format!(
                        "play {playing}, camera {camera}, counter {counter}, panel {panel}"
                    );
                    assert_eq!(said(&mut a, &ctx), want, "{what}");
                }
            }
        }
        // `fps` in the console, the panel open.
        a.play_cam = Some(a.cam);
        a.sysmon.on = true;
        assert_eq!(said(&mut a, &ctx), [0, 1]);
        a.console_submit("fps");
        assert_eq!(said(&mut a, &ctx), [1, 0]);
    }

    /// The panel moved over the counter: that is painted after it.
    #[test]
    fn the_panel_does_not_hide_the_counter() {
        let mut a = app("over");
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &fio_sim::assets::default_project_root(), 9.0);
        a.egui_ctx = ctx.clone();
        (a.sysmon.on, a.sysmon.expanded) = (true, true);
        a.play_hud.look.show_fps = true;
        a.sysmon.at = Some([1e5, 5.0]);
        texts(&mut a, &ctx);
        let all = texts(&mut a, &ctx);
        let last = |s: &str| all.iter().rposition(|t| t.starts_with(s)).unwrap();
        assert!(last("FPS: ") > last("Passes"), "{all:?}");
    }

    /// The mouse held over a line: what it says exactly.
    #[test]
    fn a_line_explains_itself() {
        let mut a = app("tip");
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &fio_sim::assets::default_project_root(), 9.0);
        a.egui_ctx = ctx.clone();
        (a.sysmon.on, a.sysmon.expanded) = (true, true);
        a.sysmon.at = Some([10.0, 60.0]);
        texts(&mut a, &ctx);
        let view = a.ui.view3d.unwrap();
        // (Under the strip of tools, if there is one.)
        let top = a.strip_rect(view).map_or(view.top(), |s| s.bottom());
        let panel = Rect::from_min_size(pos2(view.left() + 10.0, top + 60.0), vec2(WIDTH, 1.0));
        let tips: Vec<_> = a.sysmon.lines().iter().map(|l| l.tip).collect();
        let mut time = 0.0;
        for (k, tip) in tips.iter().enumerate() {
            let y = under_graph(panel) + (k as f32 + 1.5) * LINE;
            let mut found = Vec::new();
            for step in 0..6 {
                time += 0.5;
                let mouse = (step == 0).then_some(pos2(panel.left() + 80.0, y));
                found = texts_at(&mut a, &ctx, time, mouse);
            }
            assert!(found.iter().any(|t| t == tip), "{k}: {tip}");
            let others = tips.iter().filter(|t| found.iter().any(|f| f == *t));
            assert_eq!(others.count(), 1, "one at a time");
        }
    }
}

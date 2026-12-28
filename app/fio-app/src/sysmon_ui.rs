//! The System Monitor over the 3D view (F3 in the editor and in Play, Debug
//! > Sysmon, `[Display] always_show_sysmon`), and the camera's position
//! (Debug > Position, the console's `pos`): two of the engine's own GUIs
//! (`engine_gui.rs`), `assets/gui/sysmon.fiogui` with `sysmon_folded.fiogui`
//! and `assets/gui/pos.fiogui`. Hidden or folded, Sysmon measures nothing; opened it measures five frames a second (sysmon.rs),
//! and asks for no frame of its own but to show the last picture's figures.

use crate::gfx::Gfx;
use crate::App;
use egui::Rect;
use fio_app::engine_gui::{Asked, EngineGui, Place, Values};
use fio_app::gpu_memory::Source;
use fio_app::sysmon::{self, Line, Monitor, World, POINTS};
use fio_world::kind::Kind;
use std::time::Duration;

#[derive(Default)]
pub(crate) struct SysMon {
    pub(crate) on: bool,
    pub(crate) expanded: bool,
    pub(crate) gui: EngineGui,
    pub(crate) monitor: Monitor,
    /// Debug > Debug Tables is open, which shows some of the figures too.
    tables: bool,
    /// What the World has, as it was last synced.
    pub(crate) world: World,
    /// Who tells how much GPU memory is in use.
    pub(crate) memory: Source,
}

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
        self.sysmon.gui.anew(&mut self.gui_over);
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
        let renderer = match self.lighting {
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

    /// Whether the mouse is free to use a GUI of the engine's: always but
    /// while it is the game's.
    fn mouse_is_free(&self) -> bool {
        !self.playing() || self.typing_over_play()
    }

    /// The engine's own GUIs over the view's `rect`.
    pub(crate) fn engine_guis(&mut self, ui: &mut egui::Ui, rect: Rect) {
        if !self.sysmon.on && !self.tools.pos {
            return;
        }
        let place = Place {
            view: rect,
            free: self.mouse_is_free(),
            header: self.ui.settings.colours.header,
            root: &self.root,
        };
        if self.tools.pos {
            let play = self.play_cam.filter(|_| self.playing());
            let p = play.unwrap_or(self.cam).pos;
            let values = |store: &str, key: &str| {
                let axis = ["x", "y", "z"].iter().position(|a| *a == key)?;
                (store == "camera").then(|| format!("{:.3}", p[axis]))
            };
            // Under the FPS counter.
            let start = |size: egui::Vec2| [rect.width() - size.x - 5.0, 30.0];
            let (gui, over) = (&mut self.position, &mut self.gui_over);
            let asked = gui.show("pos", ui, over, &place, &Values(&values), start).1;
            if asked == Some(Asked::Close) {
                self.tools.pos = false;
                self.position.anew(&mut self.gui_over);
            }
        }
        if self.sysmon.on {
            self.gui_over.times.clear();
            self.gui_over.times.extend(self.tools.stats.times(POINTS));
            let counter = self.fps_counter_shows();
            let place = Place { root: &self.root, ..place };
            let m = &mut self.sysmon;
            let lines = m.lines();
            let shown = m.monitor.shown();
            let fps = shown.and_then(|c| c.fps);
            let time = if m.expanded { fps } else { self.play_hud.fps };
            let values = |store: &str, key: &str| {
                let line = |of: &str| lines.iter().find(|l| l.key == of);
                match (store, key) {
                    ("engine", "ms") => Some(sysmon::said(time.map(|n| 1000.0 / n), 1, "ms")),
                    ("engine", "fps") => Some(sysmon::said(fps, 0, "FPS")),
                    ("engine", "tps") => Some(sysmon::said(shown.and_then(|c| c.tps), 0, "TPS")),
                    // Never in two places.
                    ("engine", "counter") => Some(counter.to_string()),
                    ("engine", key) => match key.rsplit_once('_') {
                        Some((of, "name")) => line(of).map(|l| l.name.to_string()),
                        Some((of, "tip")) => line(of).map(|l| l.tip.to_string()),
                        _ => line(key).map(|l| l.value.clone()),
                    },
                    _ => None,
                }
            };
            let name = if m.expanded { "sysmon" } else { "sysmon_folded" };
            let (panel, asked) = m.gui.show(name, ui, &mut self.gui_over, &place, &Values(&values), |_| [10.0, 10.0]);
            m.monitor.painted();
            match asked {
                Some(Asked::Fold) => {
                    m.expanded = !m.expanded;
                    m.monitor.anew();
                    self.request_redraw();
                }
                Some(Asked::Close) => self.toggle_sysmon(),
                None => {}
            }
            // Moved over the counter, it does not hide it.
            if counter && crate::hud::fps_box(rect).intersects(panel) {
                self.play_hud.edit_fps(&ui.painter_at(rect), rect);
            }
        }
    }
}

impl SysMon {
    fn lines(&self) -> Vec<Line> {
        sysmon::lines(self.monitor.shown(), self.memory)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{pos2, vec2};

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
        let panel = a.sysmon.gui.said();
        let on = a.sysmon.on && panel.iter().any(|t| t.ends_with(" FPS"));
        [n(&|t| t.starts_with("FPS: ")), usize::from(on)]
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

    /// Moved over the counter, it does not hide it: that is painted after it.
    #[test]
    fn the_panel_does_not_hide_the_counter() {
        let mut a = app("over");
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &fio_sim::assets::default_project_root(), 9.0);
        a.egui_ctx = ctx.clone();
        (a.sysmon.on, a.sysmon.expanded) = (true, true);
        a.play_hud.look.show_fps = true;
        let counters = |a: &mut App, at| {
            a.sysmon.gui.at = Some(at);
            texts(a, &ctx);
            let all = texts(a, &ctx);
            all.iter().filter(|t| t.starts_with("FPS: ")).count()
        };
        assert_eq!(counters(&mut a, [10.0, 100.0]), 1);
        assert_eq!(counters(&mut a, [1e5, 5.0]), 2, "once more, over it");
    }

    /// The mouse held over a line: what it says exactly. Its title moves it,
    /// its arrow folds it, its cross closes it.
    #[test]
    fn it_answers_to_the_mouse() {
        let mut a = app("tip");
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &fio_sim::assets::default_project_root(), 9.0);
        a.egui_ctx = ctx.clone();
        (a.sysmon.on, a.sysmon.expanded) = (true, true);
        a.sysmon.gui.at = Some([10.0, 60.0]);
        texts(&mut a, &ctx);
        let view = a.ui.view3d.unwrap();
        // (Under the strip of tools, if there is one.)
        let top = a.strip_rect(view).map_or(view.top(), |s| s.bottom());
        let min = pos2(view.left(), top);
        let place = |a: &App, name: &str| {
            let [x, y] = a.sysmon.gui.at.unwrap();
            let r = a.sysmon.gui.place_of(name).unwrap();
            r.translate(min.to_vec2() + vec2(x, y)).center()
        };
        let lines = a.sysmon.lines();
        let mut time = 0.0;
        for l in &lines {
            let mut name = l.key.to_string();
            name[..1].make_ascii_uppercase();
            let mut found = Vec::new();
            for step in 0..6 {
                time += 0.5;
                let mouse = (step == 0).then(|| place(&a, &name));
                found = texts_at(&mut a, &ctx, time, mouse);
            }
            assert!(found.iter().any(|t| t == l.tip), "{}", l.key);
            let others = lines.iter().filter(|t| found.iter().any(|f| f == t.tip));
            assert_eq!(others.count(), 1, "one at a time");
        }
        let mut press = |a: &mut App, events: Vec<egui::Event>| {
            time += 0.1;
            let input = egui::RawInput {
                time: Some(time),
                events,
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1600.0, 1000.0))),
                ..Default::default()
            };
            a.sync_scene();
            ctx.run_ui(input, |ui| a.draw_ui(ui)).textures_delta.clear();
            a.sim_home();
        };
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        let from = place(&a, "Name");
        press(&mut a, vec![egui::Event::PointerMoved(from)]);
        press(&mut a, vec![button(from, true)]);
        for k in 1..=4 {
            let to = from + vec2(10.0, 5.0) * k as f32;
            press(&mut a, vec![egui::Event::PointerMoved(to)]);
        }
        press(&mut a, vec![button(from + vec2(40.0, 20.0), false)]);
        let [x, y] = a.sysmon.gui.at.unwrap();
        assert!(x > 30.0 && y > 65.0, "{x} {y}");
        for (name, now) in [("Fold", (true, false)), ("Fold", (true, true)), ("Close", (false, true))] {
            let at = place(&a, name);
            press(&mut a, vec![egui::Event::PointerMoved(at)]);
            press(&mut a, vec![button(at, true)]);
            press(&mut a, vec![button(at, false)]);
            press(&mut a, vec![]);
            assert_eq!((a.sysmon.on, a.sysmon.expanded), now, "{name}");
        }
    }

    /// `pos`: where the camera is, and as it goes; again, and it is gone.
    #[test]
    fn the_position_is_the_cameras() {
        let mut a = app("pos");
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &fio_sim::assets::default_project_root(), 9.0);
        a.egui_ctx = ctx.clone();
        a.console_submit("pos");
        a.cam.pos = [1.0, -2.5, 3.25];
        texts(&mut a, &ctx);
        assert_eq!(a.position.said(), ["Position", "X", "1.000", "Y", "-2.500", "Z", "3.250"]);
        a.cam.pos[0] = 2.0;
        texts(&mut a, &ctx);
        assert_eq!(a.position.said()[2], "2.000");
        a.console_submit("pos");
        assert!(!a.tools.pos);
    }
}

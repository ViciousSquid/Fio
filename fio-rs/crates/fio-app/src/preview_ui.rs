//! Running the property editor's previews (`fio_app::preview`), the eyes
//! that show a reach in the 2D views (`fio_app::radii`), and the flames
//! rows' requests.

use super::App;
use egui::{pos2, Color32, Rect, Stroke};
use fio_app::console::ToastLevel;
use fio_app::forms::{Flames, Preview};
use fio_app::preview::{BrushPreview, ModelPreview};
use fio_app::radii::{self, Reach};
use fio_app::view2d::View2D;
use fio_editor::{Command, ViewKind};
use fio_json::Value;
use fio_world::{Handle, ObjectRef};

const EXPLOSION_SOUND: &str = "assets/sounds/explode.mp3";

#[derive(Default)]
pub(crate) struct Previews {
    /// A mover or door, and the revision of the brush it was started from.
    brush: Option<(BrushPreview, u32)>,
    model: Option<ModelPreview>,
    /// The clock at the last step.
    last: Option<std::time::Instant>,
    /// Whose reach the eye shows.
    pub eye: Option<Handle>,
    /// The switched-on reaches, and the scene version they were read at.
    reaches: (u64, Vec<Reach>),
}

impl Previews {
    /// Whether the picture moves.
    pub(crate) fn running(&self) -> bool {
        self.brush.is_some() || self.model.is_some()
    }

    pub(crate) fn of(&self, o: ObjectRef) -> bool {
        match o {
            ObjectRef::Brush(h) => self.brush.as_ref().is_some_and(|(p, _)| p.brush == h),
            ObjectRef::Thing(h) => self.model.as_ref().is_some_and(|p| p.thing == h),
        }
    }

    pub(crate) fn brush(&self) -> Option<&BrushPreview> {
        self.brush.as_ref().map(|(p, _)| p)
    }

    pub(crate) fn turn(&self) -> Option<(Handle, fio_sim::entity_rows::ModelTurn)> {
        self.model.as_ref().map(|p| (p.thing, p.turn()))
    }

    /// Everything back as it was made (`stop_mover_preview`,
    /// `stop_rotate_preview`).
    pub(crate) fn stop(&mut self) {
        (self.brush, self.model, self.last) = (None, None, None);
    }
}

impl App {
    /// A preview button was pressed.
    pub(crate) fn toggle_preview(&mut self, o: ObjectRef, what: Preview) {
        if what == Preview::Explosion {
            return self.play_explosion(o);
        }
        let was = self.ui.previews.of(o);
        self.ui.previews.stop();
        if !was {
            self.start_preview(o);
        }
    }

    fn start_preview(&mut self, o: ObjectRef) {
        if self.playing() {
            return;
        }
        let w = &self.ed.world;
        let p = &mut self.ui.previews;
        match o {
            ObjectRef::Brush(h) => {
                p.brush = w.brushes.row(h).and_then(|r| Some((BrushPreview::start(w, h)?, w.brushes.revision[r])));
            }
            ObjectRef::Thing(h) => {
                let root = &self.root;
                p.model = w.things.row(h).and_then(|r| {
                    let props = &w.things.props[r];
                    ModelPreview::start(props, h, || {
                        let path = props.get("model_path").and_then(Value::as_str)?;
                        fio_sim::model_bounds::model_bounds(root, path)
                    })
                });
            }
        }
        p.last = p.running().then(std::time::Instant::now);
    }

    /// Before each frame's scene: the preview a step on. It ends when its
    /// object is no longer the one the panel shows, or Play starts; an edit
    /// starts it again with what was edited.
    pub(crate) fn preview_frame(&mut self) {
        let Some(last) = self.ui.previews.last else { return };
        let now = std::time::Instant::now();
        let elapsed = if self.opts.max_frames.is_some() { crate::TICK_DT } else { (now - last).as_secs_f64() };
        let primary = self.ed.primary();
        let w = &self.ed.world;
        let p = &mut self.ui.previews;
        p.last = Some(now);
        let mut again = false;
        let mut on = self.session.is_none();
        if let Some((b, revision)) = p.brush.as_mut() {
            let row = w.brushes.row(b.brush).filter(|_| primary == Some(ObjectRef::Brush(b.brush)));
            again = row.is_some_and(|r| w.brushes.revision[r] != *revision);
            on &= row.is_some() && b.advance(elapsed);
        }
        if let Some(m) = p.model.as_mut() {
            let row = w.things.row(m.thing).filter(|_| primary == Some(ObjectRef::Thing(m.thing)));
            match row.map(|r| &w.things.props[r]) {
                Some(props) if props.get("rotate_enabled").is_some_and(Value::truthy) => {
                    again = m.outdated(props);
                    m.advance(props, elapsed);
                }
                _ => on = false,
            }
        }
        if !on || again {
            p.stop();
        }
        if let (true, true, Some(o)) = (on, again, primary) {
            self.start_preview(o);
        }
    }

    /// The Effect panel's "Play explosion": in Play it is sent Explode;
    /// while editing its explosion is only drawn and heard.
    fn play_explosion(&mut self, o: ObjectRef) {
        self.sim_home();
        let ObjectRef::Thing(h) = o else { return };
        let Some(r) = self.ed.world.things.row(h) else { return };
        let props = &self.ed.world.things.props[r];
        let text = |k: &str| props.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
        if self.session.is_some() {
            let (name, id) = (text("name"), text("id"));
            if let Some(s) = self.session.as_mut() {
                s.fire_input_to(&mut self.ed.world, &name, &id, "Explode", "");
            }
            return;
        }
        let volume = fio_entities::prop::explosion_volume(props) as f32;
        self.scene.effects.explode(&self.ed.world, h);
        if volume > 0.0 {
            if let Ok(bytes) = std::fs::read(self.root.join(EXPLOSION_SOUND)) {
                // No sound device: the picture alone.
                let _ = self.audio.view.preview_bytes_at(EXPLOSION_SOUND, &bytes, volume);
            }
        }
    }

    /// What the flames rows asked for.
    pub(crate) fn flames_action(&mut self, h: Handle, what: Flames) {
        match what {
            Flames::Select => {
                if let Some(s) = self.ed.fire_spawner(h) {
                    self.edit(Command::Select(vec![ObjectRef::Thing(s)]));
                }
            }
            Flames::Leave(true) => {
                self.edit(Command::Flames(h, true));
                let status = self.ui.status.clone();
                self.ui.console.toast(ToastLevel::Info, &status, None);
            }
            Flames::Leave(false) => self.edit(Command::Flames(h, false)),
            Flames::Fire(path) => self.edit(Command::FlamesFire(h, path.into())),
        }
    }

    /// The circles over a 2D view.
    pub(crate) fn draw_reaches(&mut self, painter: &egui::Painter, kind: ViewKind, v: &View2D, centre: [f64; 2], rect: Rect) {
        let version = self.scene.objects_version;
        let p = &mut self.ui.previews;
        if p.reaches.0 != version {
            p.reaches = (version, radii::shown(&self.ed.world));
        }
        let eyed = p.eye.and_then(|h| radii::eyed(&self.ed.world, h));
        let (a, b) = kind.axes();
        for reach in p.reaches.1.iter().chain(&eyed) {
            if self.ed.view_hidden.contains(&ObjectRef::Thing(reach.thing)) {
                continue;
            }
            let s = v.to_screen(centre, [reach.pos[a], reach.pos[b]]);
            let edge = v.to_screen(centre, [reach.pos[a] + reach.radius, reach.pos[b]]);
            let r = (edge[0] - s[0]).abs() as f32;
            let at = pos2(s[0] as f32, s[1] as f32);
            if !rect.intersects(Rect::from_center_size(at, egui::Vec2::splat(r * 2.0 + 160.0))) {
                continue;
            }
            let [x, y, z, w] = reach.fill;
            painter.circle_filled(at, r, Color32::from_rgba_unmultiplied(x, y, z, w));
            let [x, y, z, w] = reach.line;
            let stroke = Stroke::new(1.0, Color32::from_rgba_unmultiplied(x, y, z, w));
            if reach.dashed {
                // As many dashes at any zoom.
                let n = 360;
                let points: Vec<_> =
                    (0..=n).map(|k| at + r * egui::Vec2::angled(k as f32 * std::f32::consts::TAU / n as f32)).collect();
                let dash = (r * std::f32::consts::TAU / 400.0).max(4.0);
                painter.extend(egui::Shape::dashed_line(&points, stroke, dash, dash * 0.6));
            } else {
                painter.circle_stroke(at, r, stroke);
            }
            if let Some((text, [x, y, z])) = &reach.label {
                painter.text(
                    at + egui::vec2(r + 4.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    text,
                    egui::FontId::proportional(11.0),
                    Color32::from_rgb(*x, *y, *z),
                );
            }
        }
    }
}

//! Running the property editor's previews (`fio_app::preview`), the eyes
//! that show a reach in the 2D views (`fio_app::view_marks`), and the flames
//! rows' requests.

use super::App;
use fio_app::console::ToastLevel;
use fio_app::forms::{Flames, Preview};
use fio_app::preview::{BrushPreview, ModelPreview};
use fio_editor::Command;
use fio_json::Value;
use fio_sim::explosions::ShakeRuntime;
use fio_world::{Handle, ObjectRef};

const EXPLOSION_SOUND: &str = "assets/sounds/explode.mp3";

#[derive(Default)]
pub(crate) struct Previews {
    /// A mover or door, and the revision of the brush it was started from.
    brush: Option<(BrushPreview, u32)>,
    model: Option<ModelPreview>,
    /// The clock at the last step.
    last: Option<std::time::Instant>,
    /// A LogicShake tested while editing (the view alone moves).
    shake: ShakeRuntime,
    /// Whose reach the eye shows.
    pub eye: Option<Handle>,
}

impl App {
    /// A previewed mover or door, or a lift that a scout is seen to ride, in a 2D view, where the preview carries it
    /// (its own outline stays where it was made).
    pub(crate) fn preview_2d(&self, painter: &egui::Painter, i1: usize, i2: usize, to_s: &dyn Fn([f64; 2]) -> egui::Pos2) {
        use fio_physics::MoverRuntime;
        let own = self.ui.previews.brush().and_then(|p| Some((p.brush, p.runtime(p.brush)?)));
        // (Or the lift a scout is on, with what is attached to it.)
        let lifts = self.ui.nav.watch.lifts().into_iter().flat_map(|l| l.away());
        let pen = egui::Stroke::new(2.0, crate::qt::p().accent);
        for (brush, now) in own.into_iter().chain(lifts) {
            let Some(rec) = self.ed.world.brushes.record(brush) else { continue };
            for (a, b) in fio_app::preview::carried_edges(rec, &now) {
                painter.line_segment([to_s([a[i1], a[i2]]), to_s([b[i1], b[i2]])], pen);
            }
        }
    }
}

impl Previews {
    /// Whether the picture moves.
    pub(crate) fn running(&self) -> bool {
        self.moving() || !self.shake.shakes.is_empty()
    }

    fn moving(&self) -> bool {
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
        self.shake.stop();
    }
}

impl App {
    /// A preview button was pressed.
    pub(crate) fn toggle_preview(&mut self, o: ObjectRef, what: Preview) {
        if what == Preview::Explosion {
            return self.play_explosion(o);
        }
        if let (Preview::Shake, ObjectRef::Thing(h)) = (what, o) {
            return self.test_shake(h);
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
                        fio_sim::model_cache::bounds(&mut fio_sim::assets::Assets::new(root), path)
                    })
                });
            }
        }
        p.last = p.moving().then(std::time::Instant::now);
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

    /// The editor's camera, shaken while a LogicShake is tested.
    pub(crate) fn preview_camera(&mut self, cam: crate::gfx::Camera) -> crate::gfx::Camera {
        if self.ui.previews.shake.shakes.is_empty() {
            return cam;
        }
        let now = self.scene.effects.editor_clock();
        match self.ui.previews.shake.wobble(now) {
            Some(w) => crate::shaken_camera(cam, &w),
            None => cam,
        }
    }

    /// `_test_shake`: the view shaken once, as the entity is set.
    fn test_shake(&mut self, h: Handle) {
        self.sim_home();
        let Some(r) = self.ed.world.things.row(h) else { return };
        let (intensity, duration) = fio_app::preview::shake_settings(&self.ed.world.things.props[r]);
        if let Some(s) = self.session.as_mut() {
            let now = s.render_clock();
            s.explosions.shake.start(intensity, duration, now);
        } else {
            let now = self.scene.effects.editor_clock();
            self.ui.previews.shake.start(intensity, duration, now);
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
}

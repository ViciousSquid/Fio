//! What a preview button started, played in the 3D view while editing
//! (`fio_app::preview` works out the motion). The map and the undo history
//! are never touched: a brush is drawn at a runtime transform, a model at a
//! runtime turn, an explosion from a store of its own, a shake moves only
//! the view.

use crate::gfx::Camera;
use crate::App;
use fio_app::forms::Preview;
use fio_app::preview::{BrushPreview, ModelPreview};
use fio_physics::RuntimeTable;
use fio_sim::explosions::{EffectStore, Explosions, ShakeRuntime};
use fio_world::{Handle, ObjectRef};

enum Playing {
    Brush(BrushPreview, Preview),
    Model(ModelPreview),
}

#[derive(Default)]
pub(crate) struct Previews {
    playing: Option<Playing>,
    /// The previewed brush's transform, for `Scene::sync_brush_poses`.
    pub table: RuntimeTable,
    shake: ShakeRuntime,
    /// The editor clock at the last step.
    last: f64,
}

impl Previews {
    fn object(&self) -> Option<ObjectRef> {
        match self.playing.as_ref()? {
            Playing::Brush(b, _) => Some(ObjectRef::Brush(b.brush)),
            Playing::Model(m) => Some(ObjectRef::Thing(m.rotation.handle)),
        }
    }

    /// The preview running on `o`.
    pub fn on(&self, o: ObjectRef) -> Option<Preview> {
        self.object().filter(|p| *p == o)?;
        self.playing.as_ref().map(|p| match p {
            Playing::Brush(_, kind) => *kind,
            Playing::Model(_) => Preview::Rotate,
        })
    }

    /// Something moves: the view is drawn again.
    pub fn running(&self) -> bool {
        self.playing.is_some() || !self.shake.shakes.is_empty()
    }
}

impl App {
    /// A preview button of `o`'s page: start it, or stop it when it runs.
    pub(crate) fn toggle_preview(&mut self, o: ObjectRef, kind: Preview) {
        match (kind, o) {
            (Preview::Mover | Preview::Door | Preview::Rotate, _) => {
                let was = self.previews.on(o);
                self.stop_preview();
                if was == Some(kind) || self.playing() {
                    return;
                }
                self.previews.last = self.scene.effects.editor_clock();
                self.previews.playing = match o {
                    ObjectRef::Brush(h) => BrushPreview::start(&self.ed.world, h).map(|b| Playing::Brush(b, kind)),
                    ObjectRef::Thing(h) => ModelPreview::start(&self.ed.world, h).map(Playing::Model),
                };
                if self.previews.playing.is_none() {
                    self.ui.status = "Nothing to preview: no model, or physics turns it.".into();
                }
            }
            (Preview::Shake, ObjectRef::Thing(h)) => self.test_shake(h),
            (Preview::Explosion, ObjectRef::Thing(h)) => self.play_explosion(h),
            _ => {}
        }
    }

    /// Everything back where it is authored.
    pub(crate) fn stop_preview(&mut self) {
        match self.previews.playing.take() {
            Some(Playing::Brush(b, _)) => self.previews.table.clear(b.brush),
            Some(Playing::Model(_)) => self.scene.entities.preview_turn = None,
            None => {}
        }
    }

    /// The editor's frame, before the scene is synced: a step of what
    /// plays. A preview ends with its selection, its object or as Play
    /// starts. Nothing playing: one compare.
    pub(crate) fn step_previews(&mut self) {
        if self.playing() {
            self.stop_preview();
            self.previews.shake.stop();
            self.scene.effects.end_previews();
            return;
        }
        if let Some(store) = self.scene.effects.previews.as_ref() {
            // Played out: as authored again.
            let over = store.rows.iter().all(|r| store.return_of(r.thing).is_none_or(|(_, end)| end <= self.previews.last));
            if over {
                self.scene.effects.end_previews();
            }
        }
        if !self.previews.running() && self.scene.effects.previews.is_none() {
            return;
        }
        let now = self.scene.effects.editor_clock();
        let dt = (now - self.previews.last).clamp(0.0, 0.1);
        self.previews.last = now;
        let selected = self.previews.object().is_some_and(|o| self.ed.selection.contains(&o));
        let world = &self.ed.world;
        let on = match self.previews.playing.as_mut() {
            _ if !selected => false,
            Some(Playing::Brush(b, _)) => match b.step(world, dt) {
                Some(at) => {
                    self.previews.table.set(b.brush, at);
                    true
                }
                None => false,
            },
            Some(Playing::Model(m)) => {
                let on = m.step(world, dt);
                self.scene.entities.preview_turn = Some((m.rotation.handle, m.rotation.turn()));
                on
            }
            None => false,
        };
        if !on {
            self.stop_preview();
        }
    }

    /// The editor's camera, shaken while a LogicShake is tested.
    pub(crate) fn preview_camera(&mut self, cam: Camera) -> Camera {
        if self.previews.shake.shakes.is_empty() {
            return cam;
        }
        let now = self.scene.effects.editor_clock();
        match self.previews.shake.wobble(now) {
            Some(w) => crate::shaken_camera(cam, &w),
            None => cam,
        }
    }

    /// `_test_shake`: the view shaken once, as the entity is set.
    fn test_shake(&mut self, h: Handle) {
        self.sim_home();
        let Some(r) = self.ed.world.things.row(h) else { return };
        let p = &self.ed.world.things.props[r];
        let (intensity, duration) = fio_app::preview::shake_settings(p);
        if let Some(s) = self.session.as_mut() {
            let now = s.render_clock();
            s.explosions.shake.start(intensity, duration, now);
        } else {
            let now = self.scene.effects.editor_clock();
            self.previews.shake.start(intensity, duration, now);
        }
    }

    /// `_play_effect_explosion`: in Play the entity is sent Explode; while
    /// editing its explosion is played, and nothing else happens.
    fn play_explosion(&mut self, h: Handle) {
        self.sim_home();
        let Some(r) = self.ed.world.things.row(h) else { return };
        if let Some(s) = self.session.as_mut() {
            let (name, id) = {
                let p = &self.ed.world.things.props[r];
                (fio_app::forms::text_of(p, "name", ""), self.ed.world.things.ids[r].to_string())
            };
            s.fire_input_to(&mut self.ed.world, &name, &id, "Explode", "");
            return;
        }
        let now = self.scene.effects.editor_clock();
        self.previews.last = now;
        let mut play = Explosions::default();
        play.effects = self.scene.effects.previews.take().unwrap_or_else(EffectStore::default);
        play.preview_explosion(&self.ed.world, h, now, &mut fio_ai::rng::PyRandom::new(1));
        self.audio.play(play.sounds);
        self.scene.effects.previews = Some(play.effects);
    }
}

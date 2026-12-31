//! The renderer as the app has it: made ready for its window, what became of
//! full lighting told in one line, the graphics made again with simple
//! lighting when the card gives up under it, and the end when there are none
//! at all.

use fio_app::console::ToastLevel;
use fio_app::graphics::Knob;
use fio_app::quality::Lighting;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;

use crate::gfx::Gfx;
use crate::App;

/// How often the graphics are made again before Fio gives up: a
/// card that is lost each time will be lost again.
const TRIES: u32 = 3;

impl App {
    /// `gfx` as the settings and this run want it, the view lit as `lighting`.
    /// Returns how it smooths edges, which is what the card can.
    pub(crate) fn fit_gfx(
        &mut self,
        gfx: &mut Gfx,
        lighting: Lighting,
    ) -> fio_app::antialias::Antialias {
        let scripted = self.scripted();
        if scripted {
            // Scripted runs draw the same frame every time.
            gfx.wait_for_materials();
        }
        gfx.set_hd_preset(self.opts.hd_preset);
        let antialias = gfx.set_antialias(self.ui.settings.edges());
        gfx.set_parallax(self.opts.parallax.unwrap_or(self.ui.settings.parallax));
        gfx.set_lod_bias(self.opts.lod_bias.unwrap_or(self.ui.settings.lod_bias));
        // (Begun with it already, gfx_start.rs: what came of that stands.)
        if gfx.news.is_none() {
            gfx.set_lighting(lighting);
        }
        gfx.set_anisotropy(self.ui.settings.anisotropy);
        self.rows_for(gfx);
        let ground = self.scene.terrain.enabled();
        if scripted || self.audit.is_some() {
            crate::gfx_start::all(gfx);
        } else {
            self.scene.sync_look(&self.ed.world, self.session.as_ref());
            let ambient = self.scene.look.ambient;
            self.ui.view_distance.set_map_ambient(ambient);
            self.scene.want_clouds(gfx.wanted() == Lighting::Full);
            let clouds = self.scene.look.clouds.is_some_and(|c| c.set);
            crate::gfx_start::for_map(gfx, ground, clouds);
        }
        gfx.finish_advanced(ground);
        let on = fio_app::shadow_maps::read_settings(&self.ui.settings.read_text());
        gfx.toggle_shadows(on);
        gfx.set_vsync(self.ui.settings.vsync());
        gfx.marks.show_links = self.ui.settings.prefs.show_connections;
        gfx.fog = self.ui.view_distance.uniform();
        // (It is what the settings say: nothing to tell.)
        if let Some(Ok(())) = gfx.news {
            gfx.news = None;
        }
        self.lighting = gfx.wanted();
        self.sysmon.memory = gfx.memory.source();
        self.view_ids = gfx.view_ids();
        antialias
    }

    /// Settings > Advanced's rows for `gfx` and the scene.
    pub(crate) fn rows_for(&mut self, gfx: &mut Gfx) {
        let graphics = self.ui.settings.graphics;
        self.scene.set_graphics(graphics);
        gfx.set_graphics(graphics);
        gfx.set_shadows(gfx.shadows_enabled(), graphics.get(Knob::ShadowSize) as u32);
    }

    /// The rows as the settings now have them.
    pub(crate) fn apply_graphics(&mut self) {
        self.render_home();
        if let Some(mut g) = self.gfx.take() {
            self.rows_for(&mut g);
            self.gfx = Some(g);
        } else {
            self.scene.set_graphics(self.ui.settings.graphics);
        }
    }

    /// A run that ends by itself.
    pub(crate) fn scripted(&self) -> bool {
        self.opts.max_frames.is_some() || self.opts.bench.is_some() || self.suite.is_some()
    }

    /// Everything the renderer's settings say, in effect at once: the lighting,
    /// the rows, the shadow switch, and what the console sets.
    pub(crate) fn apply_quality(&mut self) {
        let asked = self.ui.settings.graphics.lighting();
        if asked == Lighting::Full {
            // (Told where someone has just asked for it, not at each start.)
            if let Err(why) = fio_app::quality::full_here() {
                self.tell_renderer(ToastLevel::Warning, why);
            }
        }
        self.lighting = fio_app::quality::possible(asked);
        let lighting = self.lighting;
        let s = &self.ui.settings;
        let on = fio_app::shadow_maps::read_settings(&s.read_text());
        let (anisotropy, edges) = (s.anisotropy, s.edges());
        let (parallax, lod_bias) = (s.parallax, s.lod_bias);
        if let Some(g) = self.gfx_home() {
            g.set_lighting(lighting);
            g.set_anisotropy(anisotropy);
            g.set_antialias(edges);
            g.toggle_shadows(on);
            g.set_parallax(parallax);
            g.set_lod_bias(lod_bias);
        }
        self.apply_graphics();
    }

    /// The tests': this run is lit so, at High unless the file has a level.
    #[cfg(test)]
    pub(crate) fn start_lit(&mut self, lighting: Lighting) {
        let s = &mut self.ui.settings;
        s.this_run = fio_app::quality::ThisRun {
            quality: s.quality.or(Some(fio_app::quality::Quality::High)),
            lighting: Some(lighting),
        };
        s.read_graphics();
    }

    /// ... and switched to it while it runs.
    #[cfg(test)]
    pub(crate) fn set_lighting(&mut self, lighting: Lighting) {
        self.start_lit(lighting);
        self.apply_quality();
    }

    pub(crate) fn tell_renderer(&mut self, level: ToastLevel, text: String) {
        if level == ToastLevel::Error {
            eprintln!("fio-app: {text}");
        }
        self.ui.console.toast(level, text, Some("Renderer"));
    }

    /// What came of making full lighting: the view is lit by it from now on, or
    /// cannot be, and goes on as it is. (The saved setting is the user's: a failure does not
    /// write it.)
    pub(crate) fn hear_of_advanced(&mut self, news: Result<(), String>) {
        match news {
            Ok(()) => {
                let text = "Full lighting is ready".to_string();
                self.tell_renderer(ToastLevel::Success, text);
            }
            Err(why) => {
                self.lighting = Lighting::Simple;
                self.tell_renderer(ToastLevel::Error, why);
            }
        }
    }

    /// The graphics card gave up, or refused what full lighting asked of it while
    /// it drew: everything on it made anew from the map and the files, as
    /// when Fio starts, lit simply. The world, the editor and Play are not
    /// touched.
    pub(crate) fn graphics_again(&mut self, why: &str) {
        let Some(window) = self.window.clone() else {
            return;
        };
        // (Lost to it, or while it drew.)
        let advanced = self.lighting == Lighting::Full
            || self.gfx.as_ref().is_some_and(|g| g.lost_to_advanced);
        // (Not by full lighting: whoever asks for it again may have it stop again.)
        self.graphics_lost += u32::from(!advanced);
        if self.graphics_lost > TRIES {
            return self.no_graphics(&format!("The graphics card failed again and again: {why}"));
        }
        self.sim_home();
        // (A window has one surface: the old one goes first.)
        self.gfx = None;
        let mut gfx = match Gfx::new(window) {
            Ok(gfx) => gfx,
            Err(e) => return self.no_graphics(&e),
        };
        self.fit_gfx(&mut gfx, Lighting::Simple);
        for p in &self.panels {
            gfx.add_panel(p.id, p.window.clone());
        }
        // The letters' picture, whole; the interface's other pictures are
        // loaded again as they are next shown.
        let letters = self.egui_ctx.fonts(|f| f.image());
        let options = egui::epaint::textures::TextureOptions::LINEAR;
        gfx.keep_texture(
            egui::TextureId::default(),
            egui::epaint::ImageDelta::full(letters, options),
        );
        self.forget_pictures();
        self.gfx = Some(gfx);
        self.scene_anew();
        // (What wgpu said of a refusal is for the log.)
        eprintln!("fio-app: the graphics were made again: {why}");
        let plain = why == crate::later::FULL || why.starts_with(crate::gfx::LOST);
        let why = match plain {
            true => why,
            false => "the graphics card or its driver refused a part of it",
        };
        self.tell_renderer(
            ToastLevel::Error,
            match advanced {
                true => format!("Full lighting stopped: {why}. Simple lighting is used."),
                false => format!("The graphics were started again: {why}."),
            },
        );
    }

    /// The scene from the world again, its textures and models from their
    /// files: what the card had of them is gone, and only it had them.
    fn scene_anew(&mut self) {
        let scripted = self.scripted();
        let old = std::mem::take(&mut self.scene);
        let mut textures = fio_app::textures::Textures::new(&self.root);
        if let Some(t) = old.textures {
            textures.set_budget(t.budget);
        }
        self.scene.textures = Some(textures);
        let mut models = fio_app::models::Models::new(&self.root);
        models.blocking = scripted;
        self.scene.models = Some(models);
        self.scene.terrain.wait = scripted;
        self.scene.sky.panoramas.set_root(&self.root);
        self.scene.sky.panoramas.wait = scripted;
        self.scene.sky.cube_size = old.sky.cube_size;
        self.scene.set_graphics(old.graphics);
        self.scene.water_cheap = old.water_cheap;
        self.scene.no_reflections = old.no_reflections;
        self.scene.looks = old.looks;
        self.gui_screens = fio_app::gui_screens::GuiScreens::new(&self.root);
        self.ui.filtered_seen = None;
        self.sync_scene();
        if let Some(t) = self.scene.textures.as_mut().filter(|_| scripted) {
            t.wait();
            t.gifs.wait = true;
        }
    }

    /// The interface's pictures were the old renderer's.
    fn forget_pictures(&mut self) {
        self.net.forget_pictures();
        self.ui.icons = Default::default();
        self.ui.assets.forget_pictures();
        if let Some(items) = &mut self.ui.items {
            items.forget_pictures();
        }
        if let Some(w) = &mut self.ui.settings_win {
            w.forget_pictures();
        }
        self.key_hud.forget_pictures();
        self.split.key_hud.forget_pictures();
        self.play_hud.forget_pictures();
        self.split.hud.forget_pictures();
        self.gui_over = Default::default();
        self.pause_fx.backdrop = None;
    }

    /// No graphics, or none any more: said where it can be read (the splash
    /// is drawn without a card), and Fio ends at a key or a click.
    pub(crate) fn no_graphics(&mut self, why: &str) {
        eprintln!("fio-app: {why}");
        self.gfx = None;
        self.keep_unsaved_work();
        self.ended = Some(format!(
            "{why}\n\nFio cannot go on without graphics. Press a key to close it."
        ));
    }

    /// Fio has ended with a message: it stays till a key or a click.
    pub(crate) fn end_shown(&mut self, el: &ActiveEventLoop, ev: Option<&WindowEvent>) {
        let Some(why) = &self.ended else { return };
        let done = match ev {
            Some(WindowEvent::CloseRequested) => true,
            Some(WindowEvent::KeyboardInput { event, .. }) => event.state.is_pressed(),
            Some(WindowEvent::MouseInput { state, .. }) => state.is_pressed(),
            _ => false,
        };
        if self.splash.is_none() {
            self.splash = crate::splash::Splash::in_loop(el, &self.root);
        }
        let stays = !done && !self.scripted();
        match &mut self.splash {
            Some(s) if stays => s.say(why),
            _ => el.exit(),
        }
    }
}

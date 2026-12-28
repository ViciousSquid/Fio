//! What a map sets of the view is for its Play (Rust only). A map's logic,
//! or a game's code, may turn on fog or wireframe, but none of it is in the
//! map, and a stranger's would stay on the user's screen in the editor and
//! in the next map. So each setting a map's command changes is kept as it
//! was before, and put back when Play stops, unless the user has set it
//! since. A Play that goes on in another world keeps them until it ends.

use crate::App;
use fio_app::brush_shapes::Display;
use fio_app::collision::VisMode;
use fio_app::hd::Asked;
use fio_sim::play_camera::CameraMode;

macro_rules! view {
    ($($field:ident: $type:ty,)*) => {
        #[derive(Clone, Debug)]
        struct View { $($field: $type,)* }

        impl Hold {
            /// A command of the map's has made `after` of `before`.
            fn took(&mut self, before: &View, after: &View) {
                $(if before.$field != after.$field {
                    // (Else it is as the map itself last set it.)
                    if self.set.$field != before.$field {
                        self.before.$field = before.$field.clone();
                    }
                    self.set.$field = after.$field.clone();
                })*
            }

            /// `now` with what the map set, and nobody since, as it was.
            fn undone(&self, now: &View) -> View {
                View { $($field: if now.$field == self.set.$field { self.before.$field.clone() } else { now.$field.clone() },)* }
            }
        }
    };
}

view! {
    distance: f64,
    fog: bool,
    fog_start: Option<f64>,
    fog_end: Option<f64>,
    fog_density: f64,
    fog_color: [f64; 3],
    ambient: Option<[f64; 3]>,
    brightness: Option<f64>,
    contrast: Option<f64>,
    exposure: Option<f64>,
    // Where the renderer is only asked by the command itself.
    shadows: Option<bool>,
    display: Display,
    display_before: Display,
    camera: CameraMode,
    water_cheap: bool,
    no_reflections: bool,
    radiosity: bool,
    decal_fade: Option<f32>,
    sounds: bool,
    collision: VisMode,
    hud_style: u8,
    hud_font: Option<u8>,
    hud_opacity: f64,
    hud_fade: bool,
    hud_shown: Option<bool>,
    fps: bool,
}

/// The view as it was before the map's commands, and as they left it.
#[derive(Clone, Debug)]
pub(crate) struct Hold {
    before: View,
    set: View,
}

impl App {
    fn view_now(&mut self, shadows: bool) -> View {
        let shadows = if shadows {
            self.gfx_home().map(|g| g.shadows_enabled())
        } else {
            None
        };
        let (v, look) = (&self.ui.view_distance, &self.play_hud.look);
        View {
            distance: v.distance(),
            fog: v.fog_enabled,
            fog_start: v.fog_start(),
            fog_end: v.fog_end(),
            fog_density: v.fog_density(),
            fog_color: v.fog_color(),
            ambient: v.asked_ambient(),
            brightness: self.scene.picture.brightness,
            contrast: self.scene.picture.contrast,
            exposure: self.scene.picture.exposure,
            shadows,
            display: self.ui.display,
            display_before: self.ui.display_before,
            camera: self.ui.camera_mode,
            water_cheap: self.scene.water_cheap,
            no_reflections: self.scene.no_reflections,
            radiosity: self.scene.radiosity(),
            decal_fade: self.scene.placed.fade,
            sounds: self.tools.sounds,
            collision: self.collision.vis,
            hud_style: look.style,
            hud_font: look.font,
            hud_opacity: look.opacity,
            hud_fade: look.fade,
            hud_shown: look.runtime_visible,
            fps: look.show_fps,
        }
    }

    /// Run `line`, a command of the map's.
    pub(crate) fn hold_view(&mut self, line: &str, run: impl FnOnce(&mut App)) {
        let word = line
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_lowercase();
        let shadows = matches!(word.as_str(), "r_shadows" | "shadows");
        let before = self.view_now(shadows);
        run(self);
        // (One that ended the Play has had it put back.)
        if !self.playing() {
            return;
        }
        let after = self.view_now(shadows);
        let mut hold = self.view_hold.take().unwrap_or_else(|| {
            Box::new(Hold {
                before: before.clone(),
                set: before.clone(),
            })
        });
        hold.took(&before, &after);
        self.view_hold = Some(hold);
    }

    /// Play has stopped.
    pub(crate) fn give_back_view(&mut self) {
        let Some(hold) = self.view_hold.take() else {
            return;
        };
        let now = self.view_now(hold.set.shadows.is_some());
        let was = hold.undone(&now);
        let v = &mut self.ui.view_distance;
        v.set_distance(was.distance);
        v.fog_enabled = was.fog;
        v.set_fog_start(was.fog_start);
        v.set_fog_end(was.fog_end);
        v.set_fog_density(was.fog_density);
        v.set_fog_color(was.fog_color);
        v.set_ambient(was.ambient);
        self.scene.picture = Asked {
            brightness: was.brightness,
            contrast: was.contrast,
            exposure: was.exposure,
        };
        (self.ui.display, self.ui.display_before, self.ui.camera_mode) =
            (was.display, was.display_before, was.camera);
        self.scene.water_cheap = was.water_cheap;
        self.scene.no_reflections = was.no_reflections;
        self.scene.set_radiosity(was.radiosity);
        self.scene.placed.fade = was.decal_fade;
        self.tools.sounds = was.sounds;
        if was.collision != now.collision {
            self.collision.vis = was.collision;
            self.collision.forget_overlay();
        }
        if was.hud_fade != now.hud_fade {
            self.play_hud.set_fade(was.hud_fade);
        }
        let look = &mut self.play_hud.look;
        (look.style, look.font, look.opacity) = (was.hud_style, was.hud_font, was.hud_opacity);
        (look.runtime_visible, look.show_fps) = (was.hud_shown, was.fps);
        if let Some(on) = was.shadows.filter(|_| was.shadows != now.shadows) {
            if let Some(g) = self.gfx_home() {
                g.toggle_shadows(on);
            }
        }
        self.refresh_view();
    }

    /// Play went from one world to another with what `hold` keeps, or
    /// stopped on the way.
    pub(crate) fn view_goes_on(&mut self, hold: Option<Box<Hold>>) {
        self.view_hold = hold;
        if !self.playing() {
            self.give_back_view();
        }
    }
}

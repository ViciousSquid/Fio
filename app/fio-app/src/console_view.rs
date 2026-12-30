//! The console's view-distance, fog and render-listing commands
//! (`editor/console_commands.py`'s "VIEW DISTANCE & FAR-PLANE FOG" and
//! `cmd_render_list`), Play's `noclip` and `physics`, and `saves`.
//! Messages are Python's.
//!
//! The view distance and fog live in `UiState::view_distance`
//! (`fio_app::view_distance`); a change is copied to the renderer once,
//! when it is made, and the 3D view redraws because its uniform changed.

use crate::App;
use fio_app::view_distance::{parse_color, parse_switch, ViewDistance};
use fio_logic::pystr::{py_float_parse, py_str};

impl App {
    /// The renderer takes the view distance as it now is (`_refresh_view`).
    pub(crate) fn refresh_view(&mut self) {
        let u = self.ui.view_distance.uniform();
        if let Some(g) = self.gfx_home() {
            g.fog = u;
        }
        self.request_redraw();
    }

    /// `set_cull_distance`: the one setter (ViewDistance clamps), for the
    /// bottom bar's Cull Dist and the console alike.
    pub(crate) fn set_cull_distance(&mut self, distance: f64) {
        self.ui.view_distance.set_distance(distance);
        self.refresh_view();
    }

    /// `bound_view_horizon`: while a Big World map is streamed, in Play or
    /// round the editor's camera, nothing past its live cells is there to
    /// see, so the view ends with them (from overhead, as far as its fit
    /// says); any other time the view distance alone rules. Asked while
    /// Play's ticks run on their own thread, what was last heard of the
    /// session holds: it is asked again once a frame, where it is home.
    pub(crate) fn sync_view_limit(&mut self) {
        if self.playing() && self.session.is_none() {
            return;
        }
        let play = self.session.as_ref().filter(|_| self.playing());
        // (In a match on several machines, whoever plays at this one.)
        let places = match play.filter(|s| s.together.is_some()) {
            Some(s) => [s.seat(); 2],
            None => [0, 1],
        };
        let [mut limit, mut second] = places.map(|p| play.and_then(|s| s.view_limit(p)));
        if !self.playing() {
            limit = self.editor_stream.view_limit();
            second = limit;
        }
        let was = self.ui.view_distance.limit();
        self.ui.view_distance.set_limit(limit);
        if self.ui.view_distance.limit() != was {
            self.refresh_view();
        }
        let fog = (second != limit).then(|| {
            let mut theirs = self.ui.view_distance.clone();
            theirs.set_limit(second);
            theirs.uniform()
        });
        if let Some(g) = self.gfx.as_mut() {
            g.fog_second = fog;
        }
    }

    /// The look's ambient light is the map's, behind the console's own.
    pub(crate) fn sync_map_ambient(&mut self) {
        let ambient = self.scene.look.ambient;
        if self.ui.view_distance.set_map_ambient(ambient) {
            self.refresh_view();
        }
    }

    fn vd(&self) -> &ViewDistance {
        &self.ui.view_distance
    }

    /// `_report_fog_band(vd)`.
    fn report_fog_band(&mut self) {
        let (start, end) = self.vd().resolve();
        let far = self.vd().far_plane();
        self.log(
            "Info",
            format!("Fog: {start:.0} → {end:.0} (opaque), clip at {far:.0}"),
        );
    }

    /// `cmd_view_distance`: `r_viewdistance [units]` and its aliases.
    pub(crate) fn cmd_view_distance(&mut self, a: &str) {
        let arg = a.trim();
        if arg.is_empty() {
            let d = self.vd().distance();
            self.log("Info", format!("View distance: {d:.0} units"));
            return self.report_fog_band();
        }
        let Some(requested) = py_float_parse(arg) else {
            return self.log("Error", "Usage: r_viewdistance <units>");
        };
        self.set_cull_distance(requested);
        let d = self.vd().distance();
        if (d - requested).abs() > 0.5 {
            self.log("Warning", format!("View distance clamped to {d:.0} units."));
        } else {
            self.log("Info", format!("View distance: {d:.0} units"));
        }
        self.report_fog_band();
    }

    /// `cmd_distance_fog`: `r_distancefog [on|off]`; anything else toggles.
    pub(crate) fn cmd_distance_fog(&mut self, a: &str) {
        let wanted = if a.trim().is_empty() {
            None
        } else {
            parse_switch(a)
        };
        let vd = &mut self.ui.view_distance;
        vd.fog_enabled = wanted.unwrap_or(!vd.fog_enabled);
        self.refresh_view();
        let on = self.vd().fog_enabled;
        self.log(
            "Info",
            format!("Distance fog: {}", if on { "ON" } else { "OFF" }),
        );
        if !on {
            let far = self.vd().far_plane();
            self.log(
                "Warning",
                format!("With fog off, geometry will pop at the far plane ({far:.0} units)."),
            );
        }
    }

    /// `_warn_if_clamped(vd, requested)`.
    fn warn_if_clamped(&mut self, asked_end: f64) {
        let (_, end) = self.vd().resolve();
        if asked_end - end > 0.5 {
            let far = self.vd().far_plane();
            self.log(
                "Warning",
                format!("Fog end pulled back to {end:.0}: it must go opaque before the {far:.0} clip, or geometry pops."),
            );
        }
        self.report_fog_band();
    }

    /// `cmd_fog_distance`: `r_fogdistance <start> <end> | <end> | auto`.
    pub(crate) fn cmd_fog_distance(&mut self, a: &str) {
        let parts: Vec<&str> = a.split_whitespace().collect();
        if parts.is_empty() {
            return self.report_fog_band();
        }
        if parts[0].to_lowercase() == "auto" {
            self.ui.view_distance.set_fog_start(None);
            self.ui.view_distance.set_fog_end(None);
            self.refresh_view();
            self.log("Info", "Fog distance tracking the view distance again.");
            return self.report_fog_band();
        }
        let values: Option<Vec<f64>> = parts.iter().take(2).map(|p| py_float_parse(p)).collect();
        let Some(values) = values else {
            return self.log("Error", "Usage: r_fogdistance <start> <end> | <end> | auto");
        };
        if let [end] = values[..] {
            self.ui.view_distance.set_fog_end(Some(end));
        } else {
            self.ui.view_distance.set_fog_start(Some(values[0]));
            self.ui.view_distance.set_fog_end(Some(values[1]));
        }
        self.refresh_view();
        self.warn_if_clamped(*values.last().unwrap());
    }

    /// `cmd_fog_start`: `r_fogstart <units> | auto`.
    pub(crate) fn cmd_fog_start(&mut self, a: &str) {
        let arg = a.trim();
        if arg.is_empty() {
            return self.report_fog_band();
        }
        if arg.to_lowercase() == "auto" {
            self.ui.view_distance.set_fog_start(None);
        } else {
            let Some(v) = py_float_parse(arg) else {
                return self.log("Error", "Usage: r_fogstart <units> | auto");
            };
            self.ui.view_distance.set_fog_start(Some(v));
        }
        self.refresh_view();
        self.report_fog_band();
    }

    /// `cmd_fog_end`: `r_fogend <units> | auto`.
    pub(crate) fn cmd_fog_end(&mut self, a: &str) {
        let arg = a.trim();
        if arg.is_empty() {
            return self.report_fog_band();
        }
        if arg.to_lowercase() == "auto" {
            self.ui.view_distance.set_fog_end(None);
            self.refresh_view();
            return self.report_fog_band();
        }
        let Some(asked) = py_float_parse(arg) else {
            return self.log("Error", "Usage: r_fogend <units> | auto");
        };
        self.ui.view_distance.set_fog_end(Some(asked));
        self.refresh_view();
        self.warn_if_clamped(asked);
    }

    /// `cmd_fog_density`: `r_fogdensity <value>` (0: a linear ramp).
    pub(crate) fn cmd_fog_density(&mut self, a: &str) {
        let arg = a.trim();
        if arg.is_empty() {
            let d = self.vd().fog_density();
            let linear = if d <= 0.0 { "  (linear ramp)" } else { "" };
            return self.log("Info", format!("Fog density: {d:.4}{linear}"));
        }
        let Some(v) = py_float_parse(arg) else {
            return self.log("Error", "Usage: r_fogdensity <value>   (0 = linear ramp)");
        };
        self.ui.view_distance.set_fog_density(v);
        self.refresh_view();
        let d = self.vd().fog_density();
        self.log("Info", format!("Fog density: {d:.4}"));
    }

    /// `cmd_fog_color`: `r_fogcolor <r> <g> <b>` (and `r_clearcolor`): the
    /// fog, and the background past the far plane.
    pub(crate) fn cmd_fog_color(&mut self, a: &str) {
        let parts: Vec<&str> = a.split_whitespace().collect();
        if parts.is_empty() {
            let [r, g, b] = self.vd().fog_color();
            return self.log("Info", format!("Fog colour: [{r:.2}, {g:.2}, {b:.2}]"));
        }
        let Some(color) = parse_color(&parts) else {
            return self.log(
                "Error",
                "Usage: r_fogcolor <r> <g> <b>   (0-255 or 0.0-1.0)",
            );
        };
        self.ui.view_distance.set_fog_color(color);
        self.refresh_view();
        let [r, g, b] = self.vd().fog_color();
        self.log(
            "Info",
            format!(
                "Fog colour: [{r:.2}, {g:.2}, {b:.2}] (also the background past the far plane)"
            ),
        );
    }

    /// `r_brightness`, `r_contrast` and `r_exposure`: the map's own value
    /// (the Player Start's `hd_*` of that name) gives way to another till Fio
    /// is closed, or, from a map, till its Play stops.
    pub(crate) fn cmd_picture(&mut self, what: &str, a: &str) {
        let field = fio_sim::hd_sky::field(&format!("hd_{what}")).expect("an hd_* number");
        let word = a.split_whitespace().next().unwrap_or_default();
        if !word.is_empty() {
            let asked = match word.to_lowercase().as_str() {
                "off" | "none" | "default" => None,
                _ => match py_float_parse(word).filter(|v| v.is_finite()) {
                    Some(v) => Some(v.clamp(field.low, field.high)),
                    None => {
                        let (low, high) = (field.low, field.high);
                        let usage = format!("Usage: r_{what} <{low} to {high}> | default");
                        return self.log("Error", usage);
                    }
                },
            };
            *self.asked_picture(what) = asked;
            self.request_redraw();
        }
        let look = &self.scene.look;
        let now = match what {
            "brightness" => look.brightness,
            "contrast" => f64::from(look.contrast),
            _ => look.exposure_ev,
        };
        let now = match *self.asked_picture(what) {
            Some(v) => format!("{v:.2}"),
            None if word.is_empty() => format!("{now:.2} (the map's own)"),
            // (The next frame has it.)
            None => "the map's own".into(),
        };
        let simple = self.lighting != fio_app::quality::Lighting::Full;
        let note = if simple && what != "brightness" {
            " (shows with full lighting only; the view is lit simply)"
        } else {
            ""
        };
        let name = [&what[..1].to_uppercase(), &what[1..]].concat();
        self.log("Info", format!("{name}: {now}{note}"));
    }

    fn asked_picture(&mut self, what: &str) -> &mut Option<f64> {
        let p = &mut self.scene.picture;
        match what {
            "brightness" => &mut p.brightness,
            "contrast" => &mut p.contrast,
            _ => &mut p.exposure,
        }
    }

    /// `cmd_ambient`: `ambient <level> | <r> <g> <b> | off | default`, a light
    /// over the whole level with no entity added; `default` is the map's own.
    pub(crate) fn cmd_ambient(&mut self, a: &str) {
        let parts: Vec<&str> = a.split_whitespace().collect();
        let usage = "Usage: ambient <level> | <r> <g> <b> | off | default";
        if parts.is_empty() {
            let [r, g, b] = self.vd().ambient();
            return self.log("Info", format!("Ambient light: [{r:.2}, {g:.2}, {b:.2}]"));
        }
        if matches!(parts[0].to_lowercase().as_str(), "off" | "none") {
            self.ui.view_distance.set_ambient(Some([0.0; 3]));
        } else if parts[0].eq_ignore_ascii_case("default") {
            self.ui.view_distance.set_ambient(None);
        } else if parts.len() == 1 {
            let Some(level) = py_float_parse(parts[0]) else {
                return self.log("Error", usage);
            };
            // A lone number above 1 is a 0-255 byte.
            self.ui.view_distance.set_ambient_level(if level > 1.0 {
                level / 255.0
            } else {
                level
            });
        } else {
            let Some(color) = parse_color(&parts[..parts.len().min(3)]) else {
                return self.log("Error", usage);
            };
            self.ui.view_distance.set_ambient(Some(color));
        }
        self.refresh_view();
        let [r, g, b] = self.vd().ambient();
        self.log("Info", format!("Ambient light: [{r:.2}, {g:.2}, {b:.2}]"));
    }

    /// `cmd_render_list` (`r_list`, `r_info`): the renderer-independent
    /// settings, then the view distance and fog. The native renderer draws
    /// textured and with no water-quality cap, so those rows say so.
    pub(crate) fn cmd_render_list(&mut self) {
        let shadows = self.gfx_home().is_some_and(|g| g.shadows_enabled());
        let mut lines = vec![
            "=== Current Render Settings ===".to_string(),
            String::new(),
            format!("Quality: {}", self.quality_name()),
            format!("Lighting: {}", self.lighting.name()),
            "Display: Textured".into(),
            format!("Shadows: {}", if shadows { "ON" } else { "OFF" }),
            format!(
                "Water quality cap: {}",
                if self.scene.water_cheap {
                    "cheap (all water)"
                } else {
                    "per brush"
                }
            ),
            "--- View Distance & Fog ---".into(),
        ];
        lines.extend(
            self.vd()
                .describe()
                .into_iter()
                .map(|(k, v)| format!("{k}: {v}")),
        );
        self.log("Info", lines.join("\n"));
    }

    /// `cmd_render_shadows` (`r_shadows`, `shadows`): the renderer's shadow
    /// switch flips for this session (not saved).
    pub(crate) fn cmd_render_shadows(&mut self) {
        let Some(g) = self.gfx_home() else { return };
        let on = !g.shadows_enabled();
        g.toggle_shadows(on);
        self.request_redraw();
        self.log(
            "Info",
            format!("Shadows: {}", if on { "ON" } else { "OFF" }),
        );
    }

    /// `cam [camera] [seconds]`: 1 First Person, 2 Third Person, 3 Overhead
    /// (or a name, as Python's); alone, the next of the three. By the
    /// owner's word: Python's `cam 2` is a two-second toggle between its
    /// two cameras. A number after the camera, or a first one that is not
    /// a camera's (`cam 0`, `cam 0.5`), is how long the blend takes.
    pub(crate) fn cmd_cam(&mut self, a: &str) {
        use fio_sim::play_camera::CameraMode;
        if !self.require_play("cam") {
            return;
        }
        let (mut target, mut timed) = (None, None);
        for word in a.split_whitespace() {
            let numbered = ["1", "2", "3"].iter().position(|n| *n == word);
            if let (None, None, Some(k)) = (target, timed, numbered) {
                target = Some(CameraMode::ALL[k]);
            } else if let Some(n) = word.parse::<f64>().ok().filter(|n| n.is_finite()) {
                timed = Some(n.max(0.0));
            } else if let Some(mode) = CameraMode::parse(word) {
                target = Some(mode);
            } else {
                self.log(
                    "Warning",
                    format!("cam: ignoring unknown argument '{word}'"),
                );
            }
        }
        let seconds = timed.unwrap_or(1.0);
        let s = self.session.as_mut().unwrap();
        let mode = target.unwrap_or_else(|| s.players.camera.mode().next());
        s.change_camera(mode, seconds);
        self.ui.camera_mode = mode;
        let name = mode.name();
        if seconds > 0.0 {
            self.ui.status = format!("Camera: {name} ({seconds}s)");
            self.log("Info", format!("Camera tweening to {name} over {seconds}s"));
        } else {
            self.ui.status = format!("Camera: {name}");
            self.log("Info", format!("Camera switched to {name}"));
        }
    }

    /// `cmd_noclip`: Play's player flies through everything (its physics
    /// off). Python says the state of the physics, not of noclip.
    pub(crate) fn cmd_noclip(&mut self) {
        if !self.require_play("noclip") {
            return;
        }
        let p = &mut self.session.as_mut().unwrap().players.body;
        p.physics_enabled = !p.physics_enabled;
        let state = if p.physics_enabled { "ON" } else { "OFF" };
        self.ui.status = format!("Noclip: {state}");
        self.log("Info", format!("Noclip set to {state}"));
    }

    /// `cmd_physics`: `physics on|off|toggle`, the player's movement physics.
    pub(crate) fn cmd_physics(&mut self, a: &str) {
        if !self.require_play("physics") {
            return;
        }
        let arg = if a.is_empty() {
            "toggle".to_string()
        } else {
            a.trim().to_lowercase()
        };
        let p = &mut self.session.as_mut().unwrap().players.body;
        p.physics_enabled = match arg.as_str() {
            "on" | "1" | "true" => true,
            "off" | "0" | "false" => false,
            _ => !p.physics_enabled,
        };
        let state = if p.physics_enabled { "ON" } else { "OFF" };
        self.ui.status = format!("Physics: {state}");
        self.log("Info", format!("Physics set to {state}"));
    }

    /// `cmd_list_saves` (`saves`, `listsaves`): the `.fiosave` files in
    /// `saves/` (made when missing), with each one's map and time.
    pub(crate) fn cmd_list_saves(&mut self) {
        let dir = fio_app::user_paths::saves_dir(&self.root);
        let mut files: Vec<String> = std::fs::read_dir(&dir)
            .map(|rd| {
                rd.filter_map(|e| e.ok())
                    .filter_map(|e| e.file_name().into_string().ok())
                    .filter(|f| f.to_lowercase().ends_with(".fiosave"))
                    .collect()
            })
            .unwrap_or_default();
        files.sort();
        if files.is_empty() {
            return self.log("Info", "No saved games found.");
        }
        self.log("Info", format!("=== SAVES ({}) ===", files.len()));
        for f in files {
            let info = std::fs::read_to_string(dir.join(&f))
                .ok()
                .and_then(|text| fio_json::parse(&text).ok())
                .and_then(|d| match d {
                    fio_json::Value::Object(m) => {
                        let field = |k: &str| m.get(k).map(py_str).unwrap_or_else(|| "?".into());
                        Some(format!(
                            "  [map: {}, saved: {}]",
                            field("map"),
                            field("saved_at")
                        ))
                    }
                    _ => None,
                })
                .unwrap_or_default();
            self.log("Info", format!("  {f}{info}"));
        }
    }
}

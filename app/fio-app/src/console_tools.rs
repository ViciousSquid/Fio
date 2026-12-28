//! The console commands that look at the program itself, and what they keep
//! between frames (`editor/console_commands.py`): `missing`, `bind`, `pos`,
//! `r_presentation`, `r_vsync`, `waterquality`, `reflections`, the debug
//! drawing (`sg`, `hitboxes`, `debugsounds`), and what may be typed while
//! `pick` has something selected. Messages are Python's.

use crate::qt::ShowDialog;
use crate::ui::Dialog;
use crate::App;
use egui::{vec2, Key};
use fio_app::console::ToastLevel;
use fio_app::debug_draw::{self, Noise, SoundReach};
use fio_app::key_bindings::{self, Mods};
use fio_app::missing::{model_path, normalise, MissingFiles, MAX_REQUESTERS};
use fio_app::missing_scan::{self, brush_label, who_of as who};
use fio_app::present_stats::{self, PresentStats};
use fio_json::Value;
use fio_world::{Handle, ObjectRef};
use std::time::Instant;
use winit::keyboard::{KeyCode, ModifiersState};

/// What these commands keep.
pub(crate) struct Tools {
    pub(crate) missing: MissingFiles,
    /// A scan for everything the map and the engine name, under way.
    scan: Option<std::sync::mpsc::Receiver<(Vec<missing_scan::Found>, Vec<String>)>>,
    /// The archives not used that were told of.
    refused: Vec<String>,
    /// `[KeyBindings]`: (key, command).
    pub(crate) binds: Vec<(String, String)>,
    /// The camera's position is shown (`pos`).
    pub(crate) pos: bool,
    pub(crate) stats: PresentStats,
    /// The frame being drawn: when it began, and what it shows of Play.
    frame: Option<(Instant, present_stats::Frame)>,
    /// Nothing was to be drawn after the last frame.
    pub(crate) rest: bool,
    pub(crate) epoch: Instant,
    /// `sg`, `hitboxes` (Play's: off when it ends) and `debugsounds`.
    pub(crate) grid: bool,
    pub(crate) hitboxes: bool,
    pub(crate) sounds: bool,
    pub(crate) reach: SoundReach,
}

impl Tools {
    pub(crate) fn new(settings: &fio_app::settings::Settings) -> Tools {
        Tools {
            missing: Default::default(),
            scan: None,
            refused: Vec::new(),
            binds: key_bindings::load(&settings.read_text()),
            pos: false,
            stats: Default::default(),
            frame: None,
            rest: false,
            epoch: Instant::now(),
            grid: false,
            hitboxes: false,
            sounds: false,
            reach: Default::default(),
        }
    }
}

/// How far from the original a `clone` is put (`PICK_CLONE_OFFSET`).
pub(crate) const PICK_CLONE_OFFSET: f64 = 32.0;

/// What each kind of picked object takes (`PICK_COMMANDS`, without what
/// this Fio cannot do: `console::PICK_UNAVAILABLE`).
fn pick_verbs(kind: &str) -> &'static [&'static str] {
    match kind {
        "monster" => &["kill", "unkill", "debug", "clone"],
        "door" => &["open", "close"],
        "mover" => &["fire"],
        _ => &["freeze", "unfreeze", "save", "clone"],
    }
}

/// `on` / `off` / nothing or `toggle`: what a switch becomes. None for
/// anything else.
fn switched(a: &str, now: bool) -> Option<bool> {
    match a.trim().to_lowercase().as_str() {
        "on" | "1" | "true" => Some(true),
        "off" | "0" | "false" => Some(false),
        "" | "toggle" => Some(!now),
        _ => None,
    }
}

fn on_off(on: bool) -> &'static str {
    if on {
        "ON"
    } else {
        "OFF"
    }
}

/// The key bound to `use`, for the prompts: not one the map gives its game,
/// which gets there first.
pub(crate) fn use_key<'a>(
    binds: &'a [(String, String)],
    game: &crate::game_input::GameInput,
) -> Option<&'a str> {
    let bound = binds
        .iter()
        .find(|(k, c)| c.trim() == "use" && !game.takes(k));
    bound.map(|(k, _)| k.as_str())
}

impl App {
    // -- missing ---------------------------------------------------------------

    /// `scan_missing_files()`, as a map is loaded and as Play starts (the
    /// World home): what is named is read now, the files are looked for on
    /// a thread and told by [`App::drain_scan`].
    pub(crate) fn scan_missing_files(&mut self) {
        let wants = missing_scan::wants(&self.ed.world);
        let maps = wants
            .maps()
            .filter(|m| self.find_map(m).there())
            .map(String::from)
            .collect();
        let package = self.package.clone();
        let index = self.ui.assets.index_if_shown();
        let root = self.root.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        self.tools.scan = Some(rx);
        let ctx = self.egui_ctx.clone();
        std::thread::spawn(move || {
            let index = match index.filter(|i| i.root() == root && !i.stale()) {
                Some(i) => i,
                None => std::sync::Arc::new(fio_app::asset_index::AssetIndex::scan(&root)),
            };
            let found = wants.look(&index, package.as_deref(), &maps);
            let some = !found.is_empty() || !index.refused.is_empty();
            if tx.send((found, index.refused.clone())).is_ok() && some {
                ctx.request_repaint();
            }
        });
    }

    /// Tell what the scan found, once it is done; `wait` for it.
    pub(crate) fn drain_scan(&mut self, wait: bool) {
        use std::sync::mpsc::TryRecvError;
        let Some(rx) = &self.tools.scan else { return };
        let (found, refused) = match rx.try_recv() {
            Err(TryRecvError::Empty) if wait => rx.recv().unwrap_or_default(),
            Err(TryRecvError::Empty) => return,
            found => found.unwrap_or_default(),
        };
        self.tools.scan = None;
        for line in refused {
            // Once, not at every map.
            if !self.tools.refused.contains(&line) {
                self.ui.console.log("Error", line.clone());
                self.tools.refused.push(line);
            }
        }
        for (path, kind, by) in found {
            self.tell_missing(&path, Some(kind), &by);
        }
    }

    fn tell_missing(&mut self, path: &str, kind: Option<&str>, by: &[String]) {
        if let Some(line) = self.tools.missing.report(path, kind, by) {
            self.ui.console.toast(ToastLevel::Warning, line, None);
        }
    }

    /// What the loaders found not to be there since the last call: recorded
    /// with who names it, and each new one told as a warning toast
    /// (`report_missing`). The World must be home; nothing is looked for
    /// here, and with nothing new it is a few emptiness checks.
    pub(crate) fn drain_missing(&mut self) {
        // (path, kind when its loader says, who)
        let mut found: Vec<(String, Option<&'static str>, Vec<String>)> = Vec::new();
        let w = &self.ed.world;
        let things = |uses: &dyn Fn(usize) -> bool| -> Vec<String> {
            (0..w.things.len())
                .filter(|&r| uses(r))
                .map(|r| who(w, r))
                .take(MAX_REQUESTERS)
                .collect()
        };
        if let Some(t) = self.scene.textures.as_mut() {
            for (name, path) in std::mem::take(&mut t.missed) {
                let uses = |r: &usize| {
                    let rec = &w.brushes.records[*r];
                    fio_geometry::faces::is_textured(rec)
                        && fio_geometry::faces::face_textures(rec)
                            .iter()
                            .any(|n| *n == name)
                };
                let by = (0..w.brushes.len())
                    .filter(uses)
                    .map(|r| brush_label(w, r))
                    .take(MAX_REQUESTERS)
                    .collect();
                found.push((path, Some("texture"), by));
            }
            for path in std::mem::take(&mut self.scene.sprites.missed) {
                if !t.is_absent(&path) {
                    continue;
                }
                // The things with a property naming it.
                let names = |r: usize| {
                    let mut texts = w.things.props[r].values().filter_map(Value::as_str);
                    texts.any(|v| !v.is_empty() && path.ends_with(&normalise(v)))
                };
                found.push((path.clone(), None, things(&names)));
            }
        }
        if let Some(m) = self.scene.models.as_mut() {
            let missed =
                std::mem::take(&mut *m.cache.missed.lock().unwrap_or_else(|e| e.into_inner()));
            for name in missed.into_iter().filter(|n| !n.trim().is_empty()) {
                let by = things(&|r| {
                    w.things.props[r].get("model_path").and_then(Value::as_str)
                        == Some(name.as_str())
                });
                found.push((model_path(&name), Some("model"), by));
            }
        }
        for m in self.audio.missing() {
            let by = if m.wanted_by.is_empty() {
                Vec::new()
            } else {
                vec![m.wanted_by]
            };
            found.push((m.path, Some(m.kind), by));
        }
        for path in fio_format::user_files::take_refused(&self.root) {
            let line =
                format!("'{path}' was not opened: a map may only use the files of its project");
            self.ui.console.toast(ToastLevel::Warning, line, None);
        }
        for (path, kind, by) in found {
            self.tell_missing(&path, kind, &by);
        }
    }

    /// `cmd_missing`: `missing [clear]`.
    pub(crate) fn cmd_missing(&mut self, a: &str) {
        self.drain_scan(true);
        self.drain_missing();
        match a.trim().to_lowercase().as_str() {
            "" => {}
            "clear" => {
                let n = self.tools.missing.clear();
                // Forgotten where they are looked for, too.
                if let Some(t) = self.scene.textures.as_mut() {
                    t.forget_missing();
                }
                self.audio.view.library.forget_missing();
                return self.log("Info", format!("Forgot {n} missing file(s): each is reported again the next time it is looked for."));
            }
            _ => return self.log("Error", "Usage: missing [clear]"),
        }
        let lines: Vec<String> = (self.tools.missing.list().iter())
            .map(|m| {
                let by = if m.wanted_by.is_empty() {
                    "unknown".into()
                } else {
                    m.wanted_by.join(", ")
                };
                format!(
                    "{}: {} -- wanted by {by} (asked for {}x)",
                    m.kind, m.path, m.count
                )
            })
            .collect();
        if lines.is_empty() {
            return self.log("Info", "No missing files.");
        }
        self.ui
            .console
            .group("Info", format!("Missing files: {}", lines.len()), lines);
    }

    // -- bind --------------------------------------------------------------------

    /// `cmd_bind`: `bind <key> <command>`, or its dialog.
    pub(crate) fn cmd_bind(&mut self, a: &str) {
        if a.is_empty() {
            self.ui.dialog = Dialog::Bind {
                key: String::new(),
                command: String::new(),
                listening: true,
            };
            return self.request_redraw();
        }
        let Some((key, command)) = a.split_once(char::is_whitespace) else {
            return self.log("Error", "Usage: bind <key> <command>");
        };
        let Some(name) = key_bindings::normalise(key) else {
            return self.log(
                "Error",
                format!("bind: '{key}' is not a key (try F5, K or Ctrl+K)"),
            );
        };
        self.bind_key(name, command.trim().to_string());
    }

    /// `set_key_binding`: a key already bound asks first.
    pub(crate) fn bind_key(&mut self, key: String, command: String) {
        match self.tools.binds.iter().find(|(k, _)| *k == key) {
            Some((_, old)) => {
                self.ui.dialog = Dialog::BindOver {
                    old: old.clone(),
                    key,
                    command,
                };
                self.request_redraw();
            }
            None => self.set_binding(key, command),
        }
    }

    /// The binding, taken and saved (`save_key_bindings`).
    pub(crate) fn set_binding(&mut self, key: String, command: String) {
        let s = &self.ui.settings;
        let text = key_bindings::with_binding(&s.read_text(), &key, &command);
        if let Err(e) = s.write_text(&text) {
            return self.log("Error", format!("bind: could not save settings.ini: {e}"));
        }
        self.log("Info", format!("Bound '{key}' to '{command}'"));
        match self.tools.binds.iter_mut().find(|(k, _)| *k == key) {
            Some(b) => b.1 = command,
            None => self.tools.binds.push((key, command)),
        }
    }

    /// `use`: for a key of the user's.
    pub(crate) fn cmd_use(&mut self) {
        match self.playing() {
            true => self.press_use(),
            false => self.log("Info", "use: only in Play"),
        }
    }

    /// Play's use button: the right mouse button, or a key bound to `use`.
    pub(crate) fn press_use(&mut self) {
        if self.watching.on() && self.play_hud.state.level_complete.is_none() {
            self.watching.right = true;
            return;
        }
        if self.play_hud.state.level_complete.is_some() {
            self.confirm_level_complete();
        } else if !self.play_hud.state.dead || self.gui_play.points() {
            self.gui_play.use_button();
        }
    }

    /// Run what a press of `names` (`key_bindings::pressed`) is bound to.
    fn run_binding(&mut self, names: &[String]) -> bool {
        let Some(command) = names
            .iter()
            .find_map(|n| self.tools.binds.iter().find(|(k, _)| k == n))
            .map(|(_, c)| c.clone())
        else {
            return false;
        };
        self.console_command(&command, false);
        true
    }

    /// The user's keys while the panels have the keyboard: what is left of
    /// this frame's presses once the menus' shortcuts took theirs, with no
    /// text field typed in and no dialog up. They are taken.
    pub(crate) fn bound_keys(&mut self, ctx: &egui::Context) {
        if self.tools.binds.is_empty()
            || ctx.egui_wants_keyboard_input()
            || self.gui_editor_active()
            || !matches!(self.ui.dialog, Dialog::None)
        {
            return;
        }
        let mut presses: Vec<Vec<String>> = Vec::new();
        ctx.input_mut(|i| {
            i.events.retain(|e| {
                let egui::Event::Key {
                    key,
                    pressed: true,
                    repeat,
                    modifiers,
                    ..
                } = e
                else {
                    return true;
                };
                let names = egui_press(*key, *modifiers);
                if !names
                    .iter()
                    .any(|n| self.tools.binds.iter().any(|(k, _)| k == n))
                {
                    return true;
                }
                if !repeat {
                    presses.push(names);
                }
                false
            });
        });
        for names in presses {
            self.run_binding(&names);
        }
    }

    /// `[Shortcuts]`' keys in Play with the mouse taken: Play / Stop, the
    /// next renderer, the System Monitor, and the console where it was moved from the key below
    /// Escape (which still opens it).
    pub(crate) fn play_setting_key(&mut self, k: KeyCode) -> bool {
        let names = self.press_names(k);
        let keys = &self.ui.settings.prefs.keys;
        let is = |key: &String| names.contains(key);
        if is(&keys.play_mode) {
            self.toggle_play();
        } else if is(&keys.cycle_renderer) {
            self.cycle_renderer();
        } else if is(&keys.toggle_wireframe) {
            self.cmd_wireframe("");
        } else if is(&keys.sysmon) {
            self.toggle_sysmon();
        } else if is(&keys.console) {
            self.toggle_console();
        } else {
            return false;
        }
        true
    }

    /// Whether `k` as pressed now is one of [`Self::play_setting_key`]'s.
    pub(crate) fn is_setting_key(&self, k: KeyCode) -> bool {
        let names = self.press_names(k);
        let keys = &self.ui.settings.prefs.keys;
        [
            &keys.play_mode,
            &keys.cycle_renderer,
            &keys.toggle_wireframe,
            &keys.sysmon,
            &keys.console,
        ]
        .iter()
        .any(|key| names.contains(key))
    }

    /// What a press of `k` with the modifiers held is called.
    pub(crate) fn press_names(&self, k: KeyCode) -> Vec<String> {
        let Some(key) = code_name(k) else {
            return Vec::new();
        };
        let m = self.mods;
        let has = |f: ModifiersState| m.contains(f);
        let (ctrl, meta) = if cfg!(target_os = "macos") {
            (ModifiersState::SUPER, ModifiersState::CONTROL)
        } else {
            (ModifiersState::CONTROL, ModifiersState::SUPER)
        };
        let mods = Mods {
            meta: has(meta),
            ctrl: has(ctrl),
            alt: has(ModifiersState::ALT),
            shift: has(ModifiersState::SHIFT),
        };
        key_bindings::pressed(mods, &key)
    }

    /// The user's keys in Play with the mouse taken (Fio's own Play keys
    /// come first). True when `k` ran something.
    pub(crate) fn play_binding(&mut self, k: KeyCode) -> bool {
        if self.tools.binds.is_empty() {
            return false;
        }
        let names = self.press_names(k);
        self.run_binding(&names)
    }

    /// `_open_bind_dialog`: the key is the next one pressed.
    pub(crate) fn bind_dialog(&mut self, ctx: &egui::Context) {
        let Dialog::Bind {
            key,
            command,
            listening,
        } = &mut self.ui.dialog
        else {
            return;
        };
        if *listening {
            let press = ctx.input_mut(|i| {
                let at = i
                    .events
                    .iter()
                    .position(|e| matches!(e, egui::Event::Key { pressed: true, .. }))?;
                match i.events.remove(at) {
                    egui::Event::Key { key, modifiers, .. } => Some(egui_press(key, modifiers)),
                    _ => None,
                }
            });
            if let Some(name) = press.and_then(|p| key_bindings::normalise(p.last()?)) {
                *key = name;
                *listening = false;
            }
        }
        let (mut ok, mut cancel) = (false, false);
        egui::Window::new("Bind Key")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show_dialog(ctx, |ui| {
                ui.set_width(320.0);
                ui.label("Press the key combination to bind:");
                let shown = match (*listening, key.is_empty()) {
                    (true, _) => "Press a key...",
                    (false, true) => "Click, then press a key",
                    (false, false) => key.as_str(),
                };
                if ui
                    .add_sized(
                        [ui.available_width(), 24.0],
                        egui::Button::new(shown).selected(*listening),
                    )
                    .clicked()
                {
                    *listening = true;
                }
                ui.add_space(4.0);
                ui.label("Enter the command to execute:");
                let edit = ui.add(egui::TextEdit::singleline(command).desired_width(f32::INFINITY));
                if edit.gained_focus() {
                    *listening = false;
                }
                ok |= edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ok |= ui.button("OK").clicked();
                    cancel = ui.button("Cancel").clicked();
                });
            });
        if !ok && !cancel {
            return;
        }
        let (key, command) = (std::mem::take(key), command.trim().to_string());
        self.ui.dialog = Dialog::None;
        if cancel {
            return;
        }
        if key.is_empty() {
            self.log("Error", "No key selected");
        } else if command.is_empty() {
            self.log("Error", "No command entered");
        } else {
            self.bind_key(key, command);
        }
    }

    /// "Key Binding Conflict": the key is taken; No is the default.
    pub(crate) fn bind_over_dialog(&mut self, ctx: &egui::Context) {
        let Dialog::BindOver { key, old, command } = &self.ui.dialog else {
            return;
        };
        let mut answer = None;
        egui::Window::new("Key Binding Conflict")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .show_dialog(ctx, |ui| {
                ui.label(format!(
                    "Key '{key}' is already bound to:\n\n  {old}\n\nOverwrite?"
                ));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Yes").clicked() {
                        answer = Some(true);
                    }
                    if ui.button("No").clicked()
                        || ui.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::Enter))
                    {
                        answer = Some(false);
                    }
                });
            });
        let Some(yes) = answer else { return };
        let (key, command) = (key.clone(), command.clone());
        self.ui.dialog = Dialog::None;
        if yes {
            self.set_binding(key, command);
        }
    }

    // -- pos ---------------------------------------------------------------------

    /// `cmd_pos`: the camera's position over the 3D view, or no more
    /// (`engine_guis`).
    pub(crate) fn cmd_pos(&mut self) {
        self.tools.pos = !self.tools.pos;
        let now = if self.tools.pos { "shown" } else { "hidden" };
        self.position.anew(&mut self.gui_over);
        self.log("Info", format!("Camera position {now}"));
        self.request_redraw();
    }

    // -- the renderer ------------------------------------------------------------

    /// `cmd_presentation`: `r_presentation [reset]`.
    pub(crate) fn cmd_presentation(&mut self, a: &str) {
        if a.trim().eq_ignore_ascii_case("reset") {
            self.tools.stats.clear();
            return self.log("Info", "Presentation timings cleared");
        }
        let line = self.tools.stats.report("window");
        self.log("Info", line);
    }

    /// A frame went to the renderer, begun at `now`.
    pub(crate) fn frame_sent(&mut self, now: Instant) {
        let running = self.playing() && !self.world_paused();
        let shows = present_stats::Frame {
            serial: self.hud.map_or(0, |(_, ticks)| ticks),
            running,
            rested: std::mem::take(&mut self.tools.rest),
            ..Default::default()
        };
        self.tools.frame = Some((now, shows));
    }

    /// The renderer came back from it, `ms` after taking it.
    pub(crate) fn frame_done(&mut self, ms: f64) {
        let sent = self.tools.frame.take();
        let shown = self.gfx.as_mut().and_then(|g| g.presented.take());
        if let (Some((began, shows)), Some((present_ms, at))) = (sent, shown) {
            self.tools.stats.record(present_stats::Frame {
                at: (at - self.tools.epoch).as_secs_f64(),
                render_ms: (ms - present_ms).max(0.0),
                present_ms,
                latency_ms: (at - began).as_secs_f64() * 1000.0,
                ..shows
            });
        }
        if sent.is_some() {
            self.figures_home(shown.is_some());
        }
    }

    /// `cmd_render_vsync`: turned over, saved, and taken up at once.
    pub(crate) fn cmd_vsync(&mut self) {
        let on = !self.ui.settings.vsync();
        if let Err(e) =
            self.ui
                .settings
                .save_key("Display", "vsync", if on { "True" } else { "False" })
        {
            return self.log(
                "Error",
                format!("r_vsync: could not save settings.ini: {e}"),
            );
        }
        self.apply_vsync();
        self.log("Info", format!("VSync: {}", on_off(on)));
    }

    /// The window presents as `[Display] vsync` says.
    pub(crate) fn apply_vsync(&mut self) {
        let on = self.ui.settings.vsync();
        if let Some(g) = self.gfx_home() {
            g.set_vsync(on);
        }
    }

    /// `cmd_water_quality`: `waterquality [cheap|expensive]`, never saved.
    pub(crate) fn cmd_water_quality(&mut self, a: &str) {
        let cheap = match a
            .split_whitespace()
            .next()
            .map(str::to_lowercase)
            .as_deref()
        {
            None => !self.scene.water_cheap,
            Some("cheap") => true,
            Some("expensive") => false,
            Some(_) => return self.log("Warning", "Usage: waterquality [cheap|expensive]"),
        };
        self.scene.water_cheap = cheap;
        self.log(
            "Info",
            format!(
                "Water quality: {}",
                if cheap {
                    "cheap (all water)"
                } else {
                    "per brush"
                }
            ),
        );
        self.request_redraw();
    }

    /// `cmd_reflections`.
    pub(crate) fn cmd_reflections(&mut self, a: &str) {
        let Some(on) = switched(a, !self.scene.no_reflections) else {
            return self.log("Error", "Usage: reflections [1|0]");
        };
        self.scene.no_reflections = !on;
        self.ui.status = format!("Reflections: {}", on_off(on));
        self.log(
            "Info",
            format!("Screen-space reflections set to {}", on_off(on)),
        );
        self.request_redraw();
    }

    /// `playershadows [1|0]`: in both renderers, kept in settings.ini (not
    /// when a map says it).
    pub(crate) fn cmd_player_shadows(&mut self, a: &str, from_map: bool) {
        use fio_app::graphics::Knob;
        let Some(on) = switched(a, self.scene.graphics.on(Knob::PlayerShadows)) else {
            return self.log("Error", "Usage: playershadows [1|0]");
        };
        let mut kept = Ok(());
        if from_map {
            self.scene.graphics.set(Knob::PlayerShadows, f32::from(on));
        } else {
            for g in &mut self.ui.settings.graphics {
                g.set(Knob::PlayerShadows, f32::from(on));
            }
            self.apply_graphics();
            let word = if on { "True" } else { "False" };
            kept = (self.ui.settings).save_key("Renderer", "playershadows", word);
        }
        self.ui.status = format!("Player shadows: {}", on_off(on));
        self.log("Info", format!("Player shadows set to {}", on_off(on)));
        if let Err(e) = kept {
            self.log("Warning", format!("Player shadows not saved: {e}"));
        }
        self.request_redraw();
    }

    /// `radiosity [1|0]` (`fio_app::radiosity`): alone it is on; never saved.
    /// Where it does not show, it says so.
    pub(crate) fn cmd_radiosity(&mut self, a: &str) {
        use fio_app::{hd::Sky, renderers::Renderer};
        let on = match a.trim().to_lowercase().as_str() {
            "" | "1" | "on" => true,
            "0" | "off" => false,
            _ => return self.log("Error", "Usage: radiosity [1|0]"),
        };
        self.scene.set_radiosity(on);
        let now = format!("Radiosity: {}", if on { "on" } else { "off" });
        let shows = self.renderer == Renderer::Advanced && self.scene.look.sky != Sky::None;
        let only = if shows {
            ""
        } else {
            " (it shows only in the Advanced renderer, under a sky)"
        };
        self.log("Info", format!("{now}{only}"));
        self.ui.status = now;
        self.request_redraw();
    }

    /// `cmd_decalfade`: how far from the camera wet decals reflect.
    pub(crate) fn cmd_decalfade(&mut self, a: &str) {
        let a = a.trim();
        if a.is_empty() {
            let now = self.scene.placed.fade.map_or(1536.0, f64::from);
            return self.log(
                "Info",
                format!("Decal reflection fade: {} units", App::g(now)),
            );
        }
        let Some(v) = a.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0) else {
            return self.log(
                "Error",
                "Usage: decalfade <distance>  (0 = no decal reflections)",
            );
        };
        self.scene.placed.fade = Some(v as f32);
        let text = if v == 0.0 {
            "off".into()
        } else {
            format!("{} units", App::g(v))
        };
        self.ui.status = format!("Decal reflections fade: {text}");
        self.log("Info", format!("Decal reflection fade set to {text}"));
        self.request_redraw();
    }

    // -- the debug drawing -------------------------------------------------------

    /// `cmd_spatial_grid`.
    pub(crate) fn cmd_spatial_grid(&mut self) {
        if !self.require_play("sg") {
            return;
        }
        self.tools.grid = !self.tools.grid;
        let state = on_off(self.tools.grid);
        self.ui.status = format!("Spatial Grid: {state}");
        self.log("Info", format!("Spatial grid display set to {state}"));
        self.request_redraw();
    }

    /// `cmd_hitboxes`.
    pub(crate) fn cmd_hitboxes(&mut self, a: &str) {
        if !self.require_play("hitboxes") {
            return;
        }
        let Some(on) = switched(a, self.tools.hitboxes) else {
            return self.log("Error", "Usage: hitboxes [1|0]");
        };
        self.tools.hitboxes = on;
        self.ui.status = format!("Monster hitboxes: {}", on_off(on));
        self.log("Info", format!("Monster hitboxes set to {}", on_off(on)));
        self.request_redraw();
    }

    /// `cmd_debugsounds`: `debugsounds [on|off]`.
    pub(crate) fn cmd_debug_sounds(&mut self, a: &str) {
        let on = match a.trim().to_lowercase().as_str() {
            "" => !self.tools.sounds,
            "on" | "1" => true,
            "off" | "0" => false,
            _ => return self.log("Error", "Usage: debugsounds [on|off]"),
        };
        self.tools.sounds = on;
        self.ui.status = format!("Debug Sounds: {}", on_off(on));
        self.log("Info", format!("Sound reach display set to {}", on_off(on)));
        self.request_redraw();
    }

    /// Play ended: its overlays go with it (`debugsounds` stays asked for).
    pub(crate) fn end_debug_draw(&mut self) {
        self.tools.grid = false;
        self.tools.hitboxes = false;
        self.tools.reach.clear();
        self.end_ai_watch();
    }

    /// The scene's debug drawing as the World (home here) now is. Off,
    /// or out of Play: nothing, a few checks.
    pub(crate) fn sync_debug_draw(&mut self) {
        let _stage = fio_prof::tally::within("debug drawing");
        let mut over = Vec::new();
        self.sync_ai_debug(&mut over);
        self.sync_bot_brains();
        self.sync_inspectors();
        self.sync_view_limit();
        self.sync_big_world();
        self.count_for_sysmon();
        let t = &mut self.tools;
        let watching = self.ai_debug.watching();
        let Some(s) = self
            .session
            .as_ref()
            .filter(|_| t.grid || t.hitboxes || t.sounds || watching)
        else {
            if !self.scene.debug.is_empty() {
                self.scene.debug.set(Vec::new(), Vec::new(), Vec::new());
            }
            return;
        };
        let (mut lines, mut fills) = (Vec::new(), Vec::new());
        if t.grid {
            debug_draw::grid_lines(s.grid.cells().keys().copied(), s.grid.cell_size, &mut lines);
        }
        if t.sounds {
            let recent = s
                .monsters
                .combat
                .noise
                .recent(debug_draw::SOUND_MAX_AGE, s.clock);
            let noises: Vec<Noise<'_>> = recent
                .iter()
                .map(|e| Noise {
                    time: e.time,
                    source: &e.source,
                    pos: e.pos,
                    loudness: e.loudness,
                })
                .collect();
            t.reach.sync(
                &noises,
                |o, d, reach| s.grid.sound_hit_distances(o, d, reach),
                |x, z, y| s.grid.raycast_down(x, z, y, 0),
            );
            t.reach.draw(s.render_clock(), &mut lines, &mut fills);
        }
        if t.hitboxes {
            let w = &self.ed.world;
            fio_prof::tally::rows(w.things.len());
            for r in (0..w.things.len()).filter(|&r| w.things.kinds[r] == fio_world::Kind::Monster)
            {
                let p = &w.things.props[r];
                if w.things.hidden(r) || p.get("dead").is_some_and(Value::truthy) {
                    continue;
                }
                let at = w.things.pos[r];
                let (centre, radius) = fio_sim::combat::hit_sphere([at.x, at.y, at.z], p);
                debug_draw::sphere_lines(centre, radius, &mut over);
            }
        }
        self.scene.debug.set(lines, over, fills);
    }

    // -- pick --------------------------------------------------------------------

    /// `pick_kind(target)`.
    pub(crate) fn pick_kind(&self, target: ObjectRef) -> &'static str {
        match target {
            ObjectRef::Brush(h) => {
                let rec = self
                    .ed
                    .world
                    .brushes
                    .row(h)
                    .map(|r| &self.ed.world.brushes.records[r]);
                if rec
                    .and_then(|r| r.get("is_door"))
                    .is_some_and(Value::truthy)
                {
                    "door"
                } else {
                    "mover"
                }
            }
            ObjectRef::Thing(h) => {
                let body = self
                    .session
                    .as_ref()
                    .is_some_and(|s| s.props.row_of(h).is_some());
                if body {
                    "physics"
                } else {
                    "monster"
                }
            }
        }
    }

    /// The end of `_picked`'s line: what may be typed now.
    pub(crate) fn pick_words(&self, target: ObjectRef) -> String {
        pick_verbs(self.pick_kind(target)).join(" or ")
    }

    /// `_queue_pick(verb)`: kept until the console closes. False when no
    /// pick is on or it is not one of its words.
    pub(crate) fn queue_pick(&mut self, verb: &str) -> bool {
        use fio_app::console::PICK_UNAVAILABLE;
        let known = ["monster", "door", "mover", "physics"]
            .iter()
            .find_map(|k| pick_verbs(k).iter().find(|v| **v == verb));
        let absent = PICK_UNAVAILABLE.iter().find(|(v, _)| *v == verb);
        let Some(pick) = self
            .console_pick
            .as_ref()
            .filter(|_| known.is_some() || absent.is_some())
        else {
            return false;
        };
        if let Some((_, why)) = absent {
            self.log(
                "Warning",
                format!("pick: '{verb}' is not in this version of Fio: {why}."),
            );
            return true;
        }
        let Some(target) = pick.selected else {
            self.log(
                "Error",
                format!("pick: click something first, then type '{verb}'"),
            );
            return true;
        };
        let kind = self.pick_kind(target);
        let Some(verb) = known.filter(|v| pick_verbs(kind).contains(v)) else {
            self.log(
                "Error",
                format!(
                    "pick: a {kind} takes {}, not '{verb}'",
                    pick_verbs(kind).join(", ")
                ),
            );
            return true;
        };
        let label = self
            .console_pick_label(target)
            .map(|l| l.name)
            .unwrap_or_default();
        if let Some(pick) = self.console_pick.as_mut() {
            pick.queue.push(verb);
        }
        self.log(
            "Info",
            format!("pick: '{verb}' {label} when the console closes"),
        );
        true
    }

    /// `end_pick()`: the world resumes, and what was typed happens, in order.
    pub(crate) fn end_pick(&mut self) {
        let Some(pick) = self.console_pick.take() else {
            return;
        };
        self.play_hud.set_console_pick_label(None);
        self.want_grab = true;
        let Some(target) = pick.selected else { return };
        if pick.queue.is_empty() {
            return;
        }
        self.whole_world();
        let name = self
            .console_pick_label(target)
            .map(|l| l.name)
            .unwrap_or_default();
        for verb in pick.queue {
            let said = match (verb, target) {
                ("kill", ObjectRef::Thing(h)) => {
                    self.kill_monster(h);
                    format!("kill '{name}'")
                }
                ("unkill", ObjectRef::Thing(h)) => {
                    self.revive(h);
                    format!("unkill '{name}'")
                }
                ("debug", ObjectRef::Thing(h)) => {
                    self.show_monster_debug(Some(h));
                    format!("debug '{name}'")
                }
                ("clone", ObjectRef::Thing(h)) => {
                    let Some(s) = self.session.as_mut() else {
                        return;
                    };
                    match s.clone_thing(&mut self.ed.world, h, PICK_CLONE_OFFSET) {
                        Some((copy, id)) => format!("cloned '{name}' as '{copy}' (UUID {id})"),
                        None => format!("'{name}' is gone"),
                    }
                }
                ("save", ObjectRef::Thing(h)) => {
                    let Some(s) = self.session.as_mut() else {
                        return;
                    };
                    match s.save_placement(&mut self.ed.world, h) {
                        Some(p) => {
                            self.ed.mark_unsaved();
                            let [x, y, z] = p
                                .to_array()
                                .map(|v| fio_geometry::py::py_round(v, 0) as i64);
                            format!(
                                "'{name}' saved at ({x}, {y}, {z}): the map has unsaved changes"
                            )
                        }
                        None => format!("'{name}' is gone"),
                    }
                }
                ("freeze" | "unfreeze", ObjectRef::Thing(h)) => {
                    self.pick_physics(verb == "freeze", h, &name)
                }
                _ => {
                    // A mover starts on its Open input (start_on, forward).
                    let input = if verb == "close" { "Close" } else { "Open" };
                    let id = match target {
                        ObjectRef::Brush(h) => self
                            .ed
                            .world
                            .brushes
                            .row(h)
                            .map(|r| self.ed.world.brushes.ids[r].to_string()),
                        ObjectRef::Thing(_) => None,
                    };
                    if let Some(s) = self.session.as_mut() {
                        s.fire_input_to(
                            &mut self.ed.world,
                            &name,
                            &id.unwrap_or_default(),
                            input,
                            "",
                        );
                    }
                    format!("{verb} '{name}'")
                }
            };
            self.log("Info", format!("pick: {said}"));
        }
    }

    /// `_pick_physics`: freeze or let go of a picked physics Prop.
    fn pick_physics(&mut self, freeze: bool, h: Handle, name: &str) -> String {
        let Some(s) = self.session.as_mut() else {
            return String::new();
        };
        let w = &mut self.ed.world;
        match (
            freeze,
            if freeze {
                s.freeze_prop(w, h)
            } else {
                s.unfreeze_prop(w, h)
            },
        ) {
            (true, true) => format!("froze '{name}' where it is until Play stops"),
            (true, false) => format!("'{name}' has no physics body to freeze"),
            (false, true) => format!("let '{name}' go"),
            (false, false) => format!("'{name}' is not frozen"),
        }
    }
}

/// A press as `key_bindings` names it.
fn egui_press(key: Key, m: egui::Modifiers) -> Vec<String> {
    let name = match key {
        Key::ArrowDown => "Down",
        Key::ArrowLeft => "Left",
        Key::ArrowRight => "Right",
        Key::ArrowUp => "Up",
        Key::Escape => "Esc",
        Key::Enter => "Return",
        Key::Insert => "Ins",
        Key::Delete => "Del",
        Key::PageUp => "PgUp",
        Key::PageDown => "PgDown",
        Key::Minus => "-",
        k => k.symbol_or_name(),
    };
    // Qt's Ctrl is a Mac's Command, and its Meta the Control key.
    let (ctrl, meta) = if cfg!(target_os = "macos") {
        (m.mac_cmd, m.ctrl)
    } else {
        (m.ctrl, m.mac_cmd)
    };
    let mods = Mods {
        meta,
        ctrl,
        alt: m.alt,
        shift: m.shift,
    };
    key_bindings::pressed(mods, name)
}

/// The Qt name of a physical key (a US keyboard's), for Play, where keys go
/// by position. None: a modifier, or a key Qt has no short name for.
pub(crate) fn code_name(k: KeyCode) -> Option<String> {
    let debug = format!("{k:?}");
    if let Some(letter) = debug
        .strip_prefix("Key")
        .or_else(|| debug.strip_prefix("Digit"))
    {
        return Some(letter.to_string());
    }
    if debug
        .strip_prefix('F')
        .is_some_and(|n| n.parse::<u32>().is_ok())
    {
        return Some(debug);
    }
    let name = match k {
        KeyCode::Escape => "Esc",
        KeyCode::Tab => "Tab",
        KeyCode::Backspace => "Backspace",
        KeyCode::Enter => "Return",
        KeyCode::NumpadEnter => "Enter",
        KeyCode::Insert => "Ins",
        KeyCode::Delete => "Del",
        KeyCode::Pause => "Pause",
        KeyCode::PrintScreen => "Print",
        KeyCode::Home => "Home",
        KeyCode::End => "End",
        KeyCode::ArrowLeft => "Left",
        KeyCode::ArrowUp => "Up",
        KeyCode::ArrowRight => "Right",
        KeyCode::ArrowDown => "Down",
        KeyCode::PageUp => "PgUp",
        KeyCode::PageDown => "PgDown",
        KeyCode::CapsLock => "CapsLock",
        KeyCode::ContextMenu => "Menu",
        KeyCode::Space => "Space",
        KeyCode::Minus | KeyCode::NumpadSubtract => "-",
        KeyCode::Equal => "=",
        KeyCode::BracketLeft => "[",
        KeyCode::BracketRight => "]",
        KeyCode::Backslash => "\\",
        KeyCode::Semicolon => ";",
        KeyCode::Quote => "'",
        KeyCode::Comma => ",",
        KeyCode::Period | KeyCode::NumpadDecimal => ".",
        KeyCode::Slash | KeyCode::NumpadDivide => "/",
        KeyCode::NumpadAdd => "+",
        KeyCode::NumpadMultiply => "*",
        _ => {
            return debug
                .strip_prefix("Numpad")
                .filter(|n| n.len() == 1)
                .map(str::to_string)
        }
    };
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Ctrl` as shortcuts name it: Command on a Mac, as in Qt.
    const CTRL: egui::Modifiers = if cfg!(target_os = "macos") {
        egui::Modifiers::MAC_CMD
    } else {
        egui::Modifiers::CTRL
    };

    /// Every key a press can name is one `bind` takes, spelled the same.
    #[test]
    fn a_press_is_named_as_bind_names_it() {
        for &k in Key::ALL {
            if let Some(name) = egui_press(k, egui::Modifiers::NONE).pop() {
                if let Some(n) = key_bindings::normalise(&name) {
                    assert_eq!(n, name, "{k:?}");
                }
            }
        }
        assert_eq!(egui_press(Key::K, CTRL), ["Ctrl+K"]);
        assert_eq!(egui_press(Key::F6, egui::Modifiers::SHIFT), ["Shift+F6"]);
        for (k, name) in [
            (KeyCode::KeyK, "K"),
            (KeyCode::Digit7, "7"),
            (KeyCode::F6, "F6"),
            (KeyCode::Numpad3, "3"),
            (KeyCode::PageUp, "PgUp"),
        ] {
            assert_eq!(code_name(k).as_deref(), Some(name));
            assert_eq!(key_bindings::normalise(name).as_deref(), Some(name));
        }
        assert_eq!(code_name(KeyCode::ShiftLeft), None);
    }
}

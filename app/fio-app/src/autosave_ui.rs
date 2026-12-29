//! The app's side of autosave (`fio_app::autosave`): when one is taken, what
//! it says, and the one written at once before Play leaves the level.

use super::App;
use fio_app::autosave;
use fio_app::console::ToastLevel;
use std::path::PathBuf;
use std::time::{Duration, Instant};

impl App {
    /// `[Editor] autosave_*` as Settings has them now (`setup_autosave`).
    pub(crate) fn read_autosave_settings(&mut self) {
        self.autosave.every = autosave::interval(&self.ui.settings.read_text());
    }

    /// The map or its navigation is not as it was saved.
    fn has_unsaved_work(&self) -> bool {
        self.ed.is_modified() || self.nav_unsaved()
    }

    fn nav_beside_autosave(&self) -> Option<autosave::Beside> {
        self.ui.nav.broken.is_none().then(|| autosave::Beside { root: self.root.clone(), nav: self.ed.navigation.clone() })
    }

    /// Once a frame: hear of the writes finished, take one if it is due
    /// (`autosave`; never in Play, whose world is the game's), and ask to be
    /// woken for the next.
    pub(crate) fn autosave_frame(&mut self, ctx: &egui::Context) {
        if self.opts.max_frames.is_some() {
            return; // a scripted run leaves no files behind
        }
        for (path, result) in self.autosave.finished(Duration::ZERO) {
            self.autosave_said(&path, result);
        }
        if self.playing() || self.owner.away() {
            return;
        }
        let state = self.has_unsaved_work().then_some((self.ed.revision, self.ui.view_filters.level_version));
        let now = Instant::now();
        if self.autosave.due(state, now) {
            self.write_view_filters();
            let path = self.autosave.path(&self.root, self.ed.path.as_deref());
            self.autosave.queue(path, self.ed.level_data(), self.nav_beside_autosave());
        }
        if self.autosave.busy() {
            ctx.request_repaint_after(Duration::from_millis(250));
        } else if let Some(wait) = self.autosave.next(now) {
            ctx.request_repaint_after(wait);
        }
    }

    fn autosave_said(&mut self, path: &std::path::Path, result: Result<(), String>) {
        match result {
            Ok(()) => println!("[Autosave] Saved to {}", path.display()),
            // Said where it is seen: found out too late otherwise.
            Err(e) => {
                eprintln!("Autosave failed: {e}");
                self.ui.console.toast(ToastLevel::Warning, format!("Autosave failed: {e}"), Some("Warning"));
            }
        }
    }

    /// Write the open map to its autosave file now, and wait for it
    /// (`_write_autosave()`); the file, or `None` if it could not be written.
    pub(crate) fn autosave_now(&mut self) -> Option<PathBuf> {
        self.wait_for_autosave();
        self.write_view_filters();
        let path = self.autosave.path(&self.root, self.ed.path.as_deref());
        let result = match self.ed.level_data() {
            fio_json::Value::Object(level) => autosave::write_all(&path, &level, self.nav_beside_autosave().as_ref()),
            _ => Err("no map".into()),
        };
        let written = result.is_ok();
        self.autosave_said(&path, result);
        written.then_some(path)
    }

    /// Before Play of a map whose game has code of its own: that may be a
    /// stranger's, and one that hangs or brings Fio down is not to take the
    /// user's unsaved work with it. So it is in the autosave file first,
    /// also when the periodic autosave is off.
    pub(crate) fn keep_work_from_code(&mut self) {
        if let Some(home) = self.game_home() {
            self.keep_work_from(&home);
        }
    }

    pub(crate) fn keep_work_from(&mut self, home: &fio_app::game_code::Home) {
        let runs = self.ui.settings.prefs.run_game_code && self.has_unsaved_work();
        // (A scripted run leaves no files behind.)
        if !runs || self.untouched_generated() || self.opts.max_frames.is_some() {
            return;
        }
        if home.size().is_none() {
            return;
        }
        if let Some(path) = self.autosave_now() {
            self.log("Info", format!("This game runs code of its own: your unsaved changes are kept in {}", path.display()));
        }
    }

    /// Before a level change in Play (a LevelChanger, the console's `map`):
    /// there is no moment to ask, so the author's unsaved edits are kept in
    /// the autosave file (`_keep_unsaved_work_on_level_change`). Play is
    /// stopped first if it runs, putting the authored map back, so the file
    /// holds what the author built, not what the game did to it. Call it
    /// before the scene is replaced; `None` when there was nothing to keep
    /// or it could not be written (said either way).
    pub(crate) fn keep_unsaved_work(&mut self) -> Option<PathBuf> {
        self.sim_home();
        if self.session.is_some() {
            self.toggle_play();
        }
        if !self.has_unsaved_work() {
            return None;
        }
        let path = self.autosave_now();
        let (level, text) = match &path {
            Some(p) => {
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                (ToastLevel::Success, format!("Unsaved changes kept in maps/{name}"))
            }
            None => (ToastLevel::Error, "Could not keep unsaved changes before the world change".to_string()),
        };
        self.ui.status = text.clone();
        self.ui.console.toast(level, text, None);
        path
    }

    /// The writes under way, waited for (closing: up to 30 s).
    pub(crate) fn wait_for_autosave(&mut self) {
        for (path, result) in self.autosave.finished(Duration::from_secs(30)) {
            self.autosave_said(&path, result);
        }
    }
}

//! Going from one level to another: a LevelChanger, its inputs, the
//! console's `map` in Play, and the maps the Procedural Map Generator makes.
//!
//! Python reference: `editor/main_window.py` (`_load_level`,
//! `open_level_file`, `_on_generate_level_requested`,
//! `_on_procedural_map_generated`, `_keep_unsaved_work_on_level_change`).

use crate::App;
use fio_app::console::ToastLevel;
use fio_app::procedural::{self, Params, Rules};
use fio_editor::Editor;
use fio_json::Value;
use fio_sim::io_host::LevelChange;
use fio_sim::session::pick_start_named;

/// The level gone to.
pub(crate) enum To {
    File(std::path::PathBuf),
    /// One made with these settings.
    Generated(Params),
}

impl App {
    fn say(&mut self, level: ToastLevel, text: String) {
        self.ui.status = text.clone();
        self.ui.console.toast(level, text, None);
    }

    /// Go where a LevelChanger leads.
    pub(crate) fn follow_level_change(&mut self, change: LevelChange) {
        let to = if change.generate {
            let given = change.generator_params.map(Value::Object);
            To::Generated(Params::from_value(given.as_ref()))
        } else {
            match change.target_map.filter(|m| !m.is_empty()) {
                Some(map) => To::File(self.root.join(map)),
                None => return,
            }
        };
        self.change_level(to, &change.destination_spawn, true);
    }

    /// `create_map_data(params)`: a map made with `seed`, and what it is
    /// as an open level: untitled and unsaved.
    fn generate(&self, params: &Params, seed: i64) -> Value {
        let mut assets = fio_sim::assets::Assets::new(&self.root);
        procedural::create_map(params, seed, Rules::Fixed, |n| assets.exists(&format!("assets/textures/{n}")))
    }

    fn editor_of(&self, map: Value) -> Result<Editor, String> {
        let registry = fio_editor::default_registry(Some(&self.root));
        let mut ed = Editor::load_doc_owned(map, registry, crate::new_context(), fio_editor::editor::now_iso)
            .map_err(|e| format!("{e:?}"))?;
        ed.mark_unsaved();
        Ok(ed)
    }

    /// `_load_level` from Play: the level is read before the open one is
    /// touched, so one that cannot be gone to (no such file, not a map, no
    /// PlayerStart `spawn`) leaves Play where it is. The player keeps their
    /// weapons, and unsaved edits are kept in the autosave file (Play is no
    /// moment to ask). `from_game`: a map asked, not the user, who may open
    /// a level nobody can start in. Returns whether it is open now.
    pub(crate) fn change_level(&mut self, to: To, spawn: &str, from_game: bool) -> bool {
        self.sim_home();
        let (next, name, path) = match &to {
            To::File(path) => (
                Editor::open(path, fio_editor::default_registry(Some(&self.root)), crate::new_context())
                    .map_err(|e| format!("{e:?}")),
                path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                Some(path.clone()),
            ),
            To::Generated(params) => {
                let seed = procedural::new_seed();
                (self.editor_of(self.generate(params, seed)), format!("a new level (seed {seed})"), None)
            }
        };
        let next = match next {
            Ok(ed) => ed,
            Err(e) => {
                self.say(ToastLevel::Error, format!("Failed to load level: {e}"));
                return false;
            }
        };
        let spawn = Some(spawn).filter(|s| !s.is_empty());
        let start = pick_start_named(&next.world, spawn);
        let refused = match (spawn, &start) {
            (Some(s), None) => {
                Some(format!("LevelChanger: destination spawn '{s}' was not found in '{name}'"))
            }
            (None, None) if from_game && self.playing() => Some(format!("Level change: '{name}' has no Player Start")),
            _ => None,
        };
        if let Some(text) = refused {
            self.ui.console.log("Error", text.clone());
            self.say(ToastLevel::Error, text);
            return false;
        }
        let can_start = start.is_some();
        let was_playing = self.playing();
        let loadout = self.session.as_ref().map(|s| s.arms.loadout());
        if was_playing {
            self.toggle_play();
        }
        // A generated level nobody edited holds nothing to keep.
        if !self.untouched_generated() {
            self.keep_unsaved_work();
        }
        self.ed = next;
        self.after_load();
        match &path {
            Some(p) => self.note_recent(p),
            None => self.ui.generated = Some(self.ed.undo_serial()),
        }
        if was_playing && can_start {
            self.next_spawn = spawn.map(str::to_string);
            self.toggle_play();
            if let (Some(s), Some(l)) = (self.session.as_mut(), loadout) {
                s.arms.restore_loadout(l);
            }
        }
        match (&path, was_playing && !can_start) {
            (_, true) => self.say(ToastLevel::Warning, format!("Loaded {name}; Play stopped: it has no Player Start")),
            (Some(_), _) => self.say(ToastLevel::Success, format!("Loaded {name}")),
            (None, _) => self.say(ToastLevel::Success, format!("Generated {name}")),
        }
        true
    }

    /// `_is_untouched_generated_level()`: the open level is generator output
    /// nobody has edited.
    pub(crate) fn untouched_generated(&self) -> bool {
        self.ed.path.is_none() && self.ui.generated == Some(self.ed.undo_serial())
    }

    /// The generator window's Generate: a preview nobody edited is replaced
    /// without asking, anything else unsaved is the user's work.
    pub(crate) fn generate_map(&mut self, params: &Params) {
        self.sim_home();
        let map = self.generate(params, procedural::new_seed());
        let then = crate::ui::Pending::Generated(Box::new(map));
        if self.untouched_generated() {
            self.proceed(then);
        } else {
            self.guard_unsaved(then);
        }
    }

    /// `_on_procedural_map_generated`: open a made map, to be saved or not.
    pub(crate) fn load_generated(&mut self, map: Value) {
        if self.playing() {
            self.toggle_play();
        }
        match self.editor_of(map) {
            Ok(ed) => {
                self.ed = ed;
                self.after_load();
                self.ui.generated = Some(self.ed.undo_serial());
                self.say(ToastLevel::Success, "Generated map loaded (not saved yet)".into());
            }
            Err(e) => self.say(ToastLevel::Error, format!("Failed to load level: {e}")),
        }
    }
}

//! Going from one level to another: a LevelChanger, its inputs, the
//! console's `map` in Play, and the maps the Procedural Map Generator makes.
//!
//! Python reference: `editor/main_window.py` (`_load_level`,
//! `open_level_file`, `_on_generate_level_requested`,
//! `_on_procedural_map_generated`, `_keep_unsaved_work_on_level_change`).

use crate::loading::{Source, Then};
use crate::App;
use fio_app::console::ToastLevel;
use fio_app::procedural::{self, Params, Rules};
use fio_editor::Editor;
use fio_json::Value;
use fio_sim::io_host::LevelChange;
use fio_sim::session::pick_start_named;

/// The level gone to.
pub(crate) enum To {
    /// A map, to be read first (`loading.rs`).
    Read(Source),
    /// One made with these settings.
    Generated(Params),
}

impl App {
    pub(crate) fn say(&mut self, level: ToastLevel, text: String) {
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
                Some(map) => To::Read(self.still_guest(self.find_map(&map))),
                None => return,
            }
        };
        self.change_level(to, &change.destination_spawn, true);
    }

    /// Where the project's map `name` (`maps/next.json`) is: in the played
    /// package first; in the project; else among the user's own maps, beside
    /// the open one or in their maps folder (Rust-only: a map saved there by
    /// a built Fio leads to the ones saved beside it). A path that climbs
    /// out of those folders is only looked for in the project.
    pub(crate) fn find_map(&self, name: &str) -> Source {
        if let Some(p) = &self.package {
            if let Some(member) = p.member(name).filter(|m| m.to_lowercase().ends_with(".json")) {
                return Source::Package(p.clone(), member);
            }
        }
        let project = fio_format::user_files::in_project(&self.root, name);
        if !fio_format::user_files::inside(name) {
            return Source::File(project);
        }
        let file = name.rsplit(['/', '\\']).next().unwrap_or(name);
        if fio_format::pack_maps::is_file(&project) || matches!(file, "" | "." | "..") {
            return Source::File(project);
        }
        let beside = self.ed.path.as_deref().and_then(std::path::Path::parent).map(|d| d.join(file));
        let mine = fio_app::user_paths::user_maps_dir().join(file);
        Source::File(beside.into_iter().chain([mine]).find(|p| p.is_file()).unwrap_or(project))
    }

    /// `create_map_data(params)`: a map made with `seed`, and what it is
    /// as an open level: untitled and unsaved.
    fn generate(&self, params: &Params, seed: i64) -> Value {
        let mut assets = fio_sim::assets::Assets::new(&self.root);
        procedural::create_map(params, seed, Rules::Fixed, |n| assets.exists(&format!("assets/textures/{n}")))
    }

    fn editor_of(&self, mut map: Value) -> Result<Editor, String> {
        // Its objects are `wall_3_4_n` and the like: UUIDs from the start,
        // so that nothing changes when it is saved and opened.
        if let Some(level) = map.as_object_mut() {
            fio_editor::ids::mend(level);
        }
        let registry = fio_editor::default_registry(Some(&self.root));
        let mut ed = Editor::load_doc_owned(map, registry, crate::new_context(), fio_editor::editor::now_iso)
            .map_err(|e| format!("{e:?}"))?;
        ed.mark_unsaved();
        Ok(ed)
    }

    /// `_load_level` from Play: the level is read before the open one is
    /// touched, so one that cannot be gone to (no such file, not a map, no
    /// PlayerStart `spawn`) leaves Play where it is. The player keeps their
    /// weapons and what is in their hands, and the LogicStates their stores, and unsaved edits are kept in the autosave file (Play is no
    /// moment to ask). `from_game`: a map asked, not the user, who may open
    /// a level nobody can start in. Returns whether it is open now, or
    /// being read.
    pub(crate) fn change_level(&mut self, to: To, spawn: &str, from_game: bool) -> bool {
        self.sim_home();
        let params = match to {
            To::Read(source) => return self.load(source, Then::Level { spawn: spawn.into(), from_game }),
            To::Generated(params) => params,
        };
        if self.net_refuses_made() {
            return false;
        }
        let seed = procedural::new_seed();
        match self.editor_of(self.generate(&params, seed)) {
            Ok(next) => self.go_to_level(next, None, format!("a new world (seed {seed})"), spawn, from_game),
            Err(e) => {
                self.say(ToastLevel::Error, format!("Failed to load world: {e}"));
                false
            }
        }
    }

    /// The level is read (from `source`; none: made): go there, if it can
    /// be started in as asked.
    pub(crate) fn go_to_level(&mut self, next: Editor, source: Option<Source>, name: String, spawn: &str, from_game: bool) -> bool {
        let spawn = Some(spawn).filter(|s| !s.is_empty());
        let start = pick_start_named(&next.world, spawn);
        // (A match on the editor's map has that to go back to.)
        let same = self.match_goes_on(source.as_ref());
        let refused = match (spawn, &start) {
            (Some(s), None) => {
                Some(format!("WorldChanger: destination spawn '{s}' was not found in '{name}'"))
            }
            (None, None) if (from_game || same) && self.playing() => Some(format!("World change: '{name}' has no Player Start")),
            _ => None,
        };
        if let Some(text) = refused {
            self.ui.console.log("Error", text.clone());
            self.say(ToastLevel::Error, text);
            if self.playing() && spawn.is_none() {
                self.over_the_game("Not played: that map has no Player Start");
            }
            return false;
        }
        let can_start = start.is_some();
        let was_playing = self.playing();
        // So does what the game's own code keeps.
        self.sim_home();
        let (game, carry, data) = (self.game_home(), self.game_leaves(), self.game_code.data.take());
        // Everyone goes along, armed as they are.
        let loadouts: Vec<_> = self.session.iter().flat_map(|s| s.players.iter().map(|p| p.arms.loadout())).collect();
        // What they hold is in their hands there too.
        let in_hands: Vec<_> = self.session.iter().flat_map(|s| s.in_hands(&self.ed.world)).collect();
        // And the LogicStates' stores, whatever Stop does with the world.
        let stores = self.session.as_ref().map(|s| s.kept_stores(&self.ed.world).to_next_world());
        let view = self.view_hold.take();
        self.takes_others(true);
        if was_playing {
            self.stop_to_go_to(source.as_ref());
        }
        self.net.play.turns = false;
        // A generated level nobody edited holds nothing to keep.
        if !same && !self.untouched_generated() {
            self.keep_unsaved_work();
        }
        match &source {
            Some(s) => self.settle_package(s),
            None => (self.saves.world, self.saves.guest) = (None, None),
        }
        self.ed = next;
        self.after_load();
        if can_start {
            self.next_stores = stores;
        } else if let Some(stores) = stores {
            // (Its next Play has them, if that is not a new game.)
            self.stores = stores;
        }
        match &source {
            // (Where a map leads is not what the user opened.)
            Some(Source::File(p)) if !from_game => self.note_recent(p),
            Some(_) => {}
            None => {
                self.ui.generated = Some(self.ed.undo_serial());
                self.game_code.made_by = game.filter(|_| from_game);
            }
        }
        self.let_go_of_code();
        if was_playing && can_start {
            self.next_spawn = spawn.map(str::to_string);
            self.game_code.carry = carry;
            self.game_code.goes_on = data;
            self.toggle_play();
            self.takes_others(false);
            if loadouts.len() > 1 && self.session.as_ref().is_some_and(|s| s.players.len() < 2) {
                self.toggle_split_screen();
            }
            if let Some(s) = self.session.as_mut() {
                for (p, l) in s.players.iter_mut().zip(loadouts) {
                    p.arms.restore_loadout(l);
                }
                for (place, had) in in_hands.into_iter().enumerate() {
                    if let Some(Err(e)) = had.map(|had| s.puts_in_hand(&mut self.ed.world, place, had)) {
                        self.ui.console.log("Warning", format!("What was held stayed behind: {e}"));
                    }
                }
            }
        }
        if !self.playing() {
            self.takes_others(false);
        }
        self.view_goes_on(view);
        match (&source, was_playing && !can_start) {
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
        let map = self.generate(params, procedural::new_seed());
        self.ui.sections3.coming = None;
        self.open_generated(map);
    }

    /// Open a made map in place of the one that is open.
    pub(crate) fn open_generated(&mut self, map: Value) {
        self.sim_home();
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
                self.set_package(None);
                self.ed = ed;
                self.after_load();
                self.let_go_of_code();
                self.ui.generated = Some(self.ed.undo_serial());
                if let Some((arena, params)) = self.ui.sections3.coming.take() {
                    self.keep_sections(arena, params);
                    self.see_sections();
                }
                self.say(ToastLevel::Success, "Generated map loaded (not saved yet)".into());
            }
            Err(e) => self.say(ToastLevel::Error, format!("Failed to load world: {e}")),
        }
    }
}

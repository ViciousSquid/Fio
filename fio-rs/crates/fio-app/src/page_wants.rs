//! What the property page asks for that is more than a value of the object on
//! show, and what the settings ask for once saved.

use crate::App;
use fio_app::console::ToastLevel;
use fio_app::{forms, page_data, settings};
use fio_editor::Command;
use fio_json::Value;
use fio_world::{Handle, ObjectRef};

impl App {
    /// The Prop that opens key door `brush`, and what the page says of it.
    pub(crate) fn key_of_door(&self, brush: Handle) -> Option<(Handle, String)> {
        let w = &self.ed.world;
        let r = w.brushes.row(brush)?;
        page_data::door_key(w, &forms::text_of(&w.brushes.records[r], "door_key_name", ""))
    }

    /// What goes with an edit of `key` on `o`, in its undo step: a water's
    /// reflection probe.
    pub(crate) fn goes_with(&self, o: ObjectRef, key: &str, value: &Value) -> Option<Command> {
        let ObjectRef::Brush(h) = o else { return None };
        if key != "water_high_quality" {
            return None;
        }
        let w = &self.ed.world;
        page_data::water_quality_command(w, h, &w.brushes.records[w.brushes.row(h)?], value.truthy())
    }
}

impl App {
    /// The rest of the settings, as saved: what reads them as it goes needs
    /// nothing (`Settings::prefs`).
    pub(crate) fn apply_prefs(&mut self) {
        self.sim_home();
        if let Some(s) = self.session.as_mut() {
            s.arms.set_gore_level(self.ui.settings.prefs.gore);
        }
        self.prune_caches();
    }

    /// `set_connection_links_enabled`: the 2D views' links shown or not,
    /// kept in the settings.
    pub(crate) fn toggle_connection_links(&mut self) {
        let on = !self.ui.settings.prefs.show_connections;
        self.ui.settings.prefs.show_connections = on;
        let text = settings::set_ini(&self.ui.settings.read_text(), "Display", "show_connections", if on { "True" } else { "False" });
        if let Err(e) = self.ui.settings.write_text(&text) {
            self.ui.status = format!("Settings not saved: {e}");
        }
    }

    /// `prune_in_background`: the disk caches held under Settings > Cache
    /// limit, on a thread of their own; a toast as it is met. Not twice at
    /// once.
    pub(crate) fn prune_caches(&mut self) {
        if cfg!(test) || self.ui.pruning.as_ref().is_some_and(|t| !t.is_finished()) {
            return;
        }
        let limit = self.ui.settings.prefs.cache_limit;
        let (say, hear) = std::sync::mpsc::channel();
        self.ui.pruned = Some(hear);
        self.ui.pruning = std::thread::Builder::new()
            .name("cache-prune".into())
            .spawn(move || {
                let freed = settings::prune(&settings::cache_folders(), limit, |total| {
                    let _ = say.send(settings::full_message(total, limit));
                });
                if freed > 0 {
                    println!("[Cache] Deleted {} of least recently used cache files", settings::size_text(freed));
                }
            })
            .ok();
    }

    /// The pruning's toast, if it has one to show.
    pub(crate) fn pruning_said(&mut self) {
        let said = self.ui.pruned.as_ref().map(|r| r.try_recv());
        match said {
            Some(Ok(text)) => self.ui.console.toast(ToastLevel::Info, text, None),
            Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => self.ui.pruned = None,
            _ => {}
        }
    }

    /// `create_light_volume_from_brush`: the brush becomes a LightVolume
    /// that fills its box, its source at the centre, selected: one undo
    /// step. A locked brush is left alone.
    pub(crate) fn light_volume_from_brush(&mut self, brush: Handle) {
        self.sim_home();
        let Some(rec) = self.ed.world.brushes.record(brush) else { return };
        if rec.get("lock").is_some_and(Value::truthy) {
            self.ui.console.toast(ToastLevel::Error, "Cannot replace a locked brush", None);
            return;
        }
        let entity = page_data::light_volume_filling(rec);
        self.edit_now(Command::Together {
            label: "Convert to Light Volume".into(),
            commands: vec![
                Command::RemoveObjects { label: "Convert to Light Volume".into(), objects: vec![ObjectRef::Brush(brush)] },
                Command::AddEntities { label: "Convert to Light Volume".into(), entities: vec![entity], select: true },
            ],
        });
        self.ui.console.toast(ToastLevel::Info, "Light Volume created from the brush", None);
    }
}

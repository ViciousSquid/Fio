//! What the property page's rows need from the rest of the map
//! (`forms_extra_ui::Around`) and what they asked for that is more than a
//! value of the object on show (`forms_extra_ui::Wants`).

use crate::forms_extra_ui::Flames;
use crate::props_ui::check;
use crate::App;
use fio_app::console::ToastLevel;
use fio_app::{forms, page_data, props, settings};
use fio_editor::Command;
use fio_json::{Map, Value};
use fio_world::{Handle, ObjectRef};

const PLAIN_FIRE: &str = forms::FIRE_VARIANTS[0].1;

impl App {
    /// Fill the page's `Around`: the map's part after an edit, the previews
    /// and eyes every frame (compares).
    pub(crate) fn read_around(&mut self, o: ObjectRef) {
        let previewing = self.previews.on(o);
        let eyes = match o {
            ObjectRef::Thing(h) => [self.ui.eyes.blast == Some(h), self.ui.eyes.hearing == Some(h)],
            ObjectRef::Brush(_) => [false; 2],
        };
        let edits = self.edits_applied;
        let form = self.page.form_mut();
        (form.around.previewing, form.around.eyes) = (previewing, eyes);
        if form.around_at == Some(edits) {
            return;
        }
        form.around_at = Some(edits);
        let w = &self.ed.world;
        match o {
            ObjectRef::Thing(h) => {
                let Some(r) = w.things.row(h) else { return };
                let flames = page_data::linked_fire_spawner(w, h).and_then(|s| w.things.row(s)).map(|s| {
                    let p = &w.things.props[s];
                    let fire = p.get(forms::SPAWNED).and_then(Value::as_object).map(|f| forms::text_of(f, "fire_texture", PLAIN_FIRE));
                    (forms::text_of(p, "name", "?"), fire.unwrap_or_default())
                });
                let rest = if props::token(&w.things.kind[r]) == "playerstart" { hd_of_others(w, h) } else { Map::new() };
                let form = self.page.form_mut();
                (form.around.flames, form.around.hd_rest) = (flames, rest);
            }
            ObjectRef::Brush(h) => {
                let Some(r) = w.brushes.row(h) else { return };
                let key = forms::text_of(&w.brushes.records[r], "door_key_name", "");
                let line = page_data::door_key(w, &key).map(|(_, line)| line);
                self.page.form_mut().around.key = line;
            }
        }
    }

    /// Do what the rows asked for this frame.
    pub(crate) fn page_wants(&mut self, o: ObjectRef) {
        let wants = std::mem::take(&mut self.page.form_mut().wants);
        if let Some(p) = wants.preview {
            self.toggle_preview(o, p);
        }
        let ObjectRef::Thing(h) = o else {
            if let (true, ObjectRef::Brush(b)) = (wants.key, o) {
                let w = &self.ed.world;
                let key = w.brushes.row(b).map(|r| forms::text_of(&w.brushes.records[r], "door_key_name", ""));
                if let Some((prop, _)) = key.and_then(|k| page_data::door_key(w, &k)) {
                    self.edit(Command::Select(vec![ObjectRef::Thing(prop)]));
                }
            }
            return;
        };
        if let Some((eye, on)) = wants.eye {
            *self.ui.eyes.slot(eye) = on.then_some(h);
        }
        let Some(flames) = wants.flames else { return };
        let linked = page_data::linked_fire_spawner(&self.ed.world, h);
        match flames {
            Flames::Add => {
                let id = self.ed.cx.ids.new_id();
                if let Some((c, said)) = page_data::add_fire_spawner(&self.ed.world, h, id, PLAIN_FIRE) {
                    self.edit(c);
                    self.ui.status = said;
                }
            }
            Flames::Remove => {
                if let Some(c) = page_data::remove_fire_spawner(&self.ed.world, h) {
                    self.edit(c);
                }
            }
            Flames::Select => {
                if let Some(s) = linked {
                    self.edit(Command::Select(vec![ObjectRef::Thing(s)]));
                }
            }
            Flames::Fires(fire) => {
                if let Some(c) = linked.and_then(|s| page_data::set_fires(&self.ed.world, s, fire)) {
                    self.edit(c);
                }
            }
        }
    }

    /// What goes with an edit of `key` on `o`, in its undo step: a water's
    /// reflection probe, an HD sky taken off the starts that are not the
    /// primary.
    pub(crate) fn goes_with(&self, o: ObjectRef, key: &str, value: &Value) -> Vec<Command> {
        let w = &self.ed.world;
        match o {
            ObjectRef::Brush(h) if key == "water_high_quality" => w
                .brushes
                .row(h)
                .and_then(|r| page_data::water_quality_command(w, h, &w.brushes.records[r], value.truthy()))
                .into_iter()
                .collect(),
            ObjectRef::Thing(h) if key.starts_with("hd_") => (0..w.things.len())
                .filter(|&r| w.things.handle(r) != h && props::token(&w.things.kind[r]) == "playerstart")
                .filter_map(|r| {
                    let mut p = w.things.props[r].clone();
                    let n = p.len();
                    for f in fio_sim::hd_sky::FIELDS.iter() {
                        p.remove(f.key);
                    }
                    (p.len() != n).then(|| Command::SetThingProps { thing: w.things.handle(r), label: "HD Sky".into(), props: p })
                })
                .collect(),
            _ => Vec::new(),
        }
    }
}

/// The HD sky values the starts other than `h` hold.
fn hd_of_others(w: &fio_world::World, h: fio_world::Handle) -> Map {
    let others: Vec<&Map> = (0..w.things.len())
        .filter(|&r| w.things.handle(r) != h && props::token(&w.things.kind[r]) == "playerstart")
        .map(|r| &w.things.props[r])
        .collect();
    fio_sim::hd_sky::resolve_properties(None, &others)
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

    /// The selected terrain's page (`populate_for_terrain`): its name, its
    /// lock, and the way into its editor.
    pub(crate) fn terrain_page(&mut self, ui: &mut egui::Ui) {
        let Some((i, name, locked)) = self.selected_terrain() else { return };
        ui.label(egui::RichText::new(format!("Terrain: {name}")).strong().color(egui::Color32::from_rgb(0x8F, 0xBC, 0x8F)));
        ui.add_space(4.0);
        let lock = check(ui, "Prevent selection/editing", locked, true).on_hover_text(
            "Locked, the terrain is not picked by a click in the 3D view and\n\
             its editor does not open -- the same lock a brush has.\n\
             Select it from the Scene Hierarchy to unlock it.",
        );
        if lock.clicked() {
            self.lock_terrain(i, !locked);
        }
        ui.add_space(4.0);
        ui.add_enabled_ui(!locked, |ui| {
            let r = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::hover()).0;
            let id = ui.make_persistent_id("terrain-edit");
            if crate::qt::strong_button(ui, r, id, "EDIT").on_hover_text("Open the Terrain Editor").clicked() {
                self.open_terrain_editor();
            }
        });
    }
}

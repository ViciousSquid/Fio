//! A mirror brush's Fade Distance, under its General properties
//! (`fio_app::mirror_views::FADE_KEY`).

use fio_app::mirror_views::{fade_of, has_mirror, FADE_KEY, MIN_FADE};
use fio_editor::Command;
use fio_json::Value;
use fio_world::ObjectRef;

use crate::App;

const TIP: &str =
    "How far away the mirror still reflects: it fades to plain glass over the last quarter. \
                   It follows the view's cull distance, and can be set lower.";

impl App {
    pub(crate) fn mirror_rows(&mut self, ui: &mut egui::Ui, o: ObjectRef) {
        let w = &self.ed.world;
        let record = |o: ObjectRef| match o {
            ObjectRef::Brush(h) => w.brushes.row(h).map(|r| &w.brushes.records[r]),
            ObjectRef::Thing(_) => None,
        };
        let Some(b) = record(o).filter(|b| has_mirror(b)) else {
            return;
        };
        let cull = self.ui.view_distance.far_plane();
        let own = fade_of(b);
        let now = own.map_or(cull, |v| v.min(cull));
        let mut to: Option<Option<f64>> = None;
        crate::props_ui::group(ui, "Mirror", |ui| {
            ui.horizontal(|ui| {
                ui.label("Fade Distance:").on_hover_text(TIP);
                // While it is dragged or typed, the value waits here.
                let id = ui.make_persistent_id(("mirror fade", o));
                let mut v = ui.data(|d| d.get_temp::<f64>(id)).unwrap_or(now);
                let r = ui
                    .add(
                        egui::DragValue::new(&mut v)
                            .range(MIN_FADE..=cull.max(MIN_FADE))
                            .speed(8.0)
                            .max_decimals(0),
                    )
                    .on_hover_text(TIP);
                if r.changed() {
                    ui.data_mut(|d| d.insert_temp(id, v));
                }
                if r.drag_stopped()
                    || r.lost_focus()
                    || (r.changed() && !r.dragged() && !r.has_focus())
                {
                    ui.data_mut(|d| d.remove::<f64>(id));
                    if v.round() != now.round() {
                        to = Some((v < cull).then_some(v.round()));
                    }
                }
                ui.add_space(12.0);
                let synced = own.is_none();
                if crate::props_ui::check(ui, "Same as cull distance", synced, true)
                    .on_hover_text(TIP)
                    .clicked()
                {
                    to = Some(synced.then_some(now.round()));
                }
            });
            if let Some(v) = own.filter(|v| *v > cull) {
                ui.label(format!(
                    "Set to {v:.0}: the cull distance is nearer, so it goes by that."
                ));
            }
        });
        let Some(to) = to else { return };
        // Every selected mirror brush, one step.
        let mut targets = vec![o];
        targets.extend(self.ed.selection.iter().copied().filter(|t| *t != o));
        let label = "Mirror Fade Distance";
        let commands: Vec<Command> = targets
            .into_iter()
            .filter_map(|t| {
                let (ObjectRef::Brush(brush), Some(b)) = (t, record(t)) else {
                    return None;
                };
                if !has_mirror(b) || fade_of(b) == to {
                    return None;
                }
                let mut record = b.clone();
                match to {
                    Some(v) => {
                        record.insert(FADE_KEY, Value::Float(v));
                    }
                    None => {
                        record.remove(FADE_KEY);
                    }
                }
                Some(Command::SetBrushRecord {
                    brush,
                    label: label.into(),
                    record,
                })
            })
            .collect();
        if !commands.is_empty() {
            self.cmds.push(Command::Together {
                label: label.into(),
                commands,
            });
        }
    }
}

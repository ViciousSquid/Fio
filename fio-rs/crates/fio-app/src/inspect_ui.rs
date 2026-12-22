//! The Inspect windows (`editor/entity_inspector.py`, the hierarchy's
//! right-click menu): one to an entity, beside the 3D view, read again four
//! times a second, so what Play changes is seen changing.

use crate::qt::{self, ShowDialog};
use crate::App;
use egui::{vec2, Color32};
use fio_app::inspect::Inspected;
use fio_world::Handle;
use std::time::{Duration, Instant};

/// `REFRESH_MS`.
const REFRESH: Duration = Duration::from_millis(250);
const SIZE: egui::Vec2 = vec2(380.0, 460.0);

#[derive(Default)]
pub(crate) struct Inspectors {
    open: Vec<Inspected>,
    /// When they were last read.
    at: Option<Instant>,
    /// The one to bring to the front.
    raise: Option<String>,
}

impl App {
    /// `show_entity_inspector(entity)`: open its window, or raise it.
    pub(crate) fn inspect(&mut self, thing: Handle) {
        self.whole_world();
        let Some(new) = Inspected::new(&self.ed.world, thing) else { return };
        self.inspectors.raise = Some(new.id.clone());
        if !self.inspectors.open.iter().any(|i| i.thing == new.thing) {
            self.inspectors.open.push(new);
        }
        self.request_redraw();
    }

    /// Where the World is home: read the entities again.
    pub(crate) fn sync_inspectors(&mut self) {
        let i = &mut self.inspectors;
        if i.open.is_empty() || i.at.is_some_and(|t| t.elapsed() < REFRESH) {
            return;
        }
        i.at = Some(Instant::now());
        for entity in &mut i.open {
            entity.refresh(&self.ed.world);
        }
    }

    pub(crate) fn inspect_windows(&mut self, ctx: &egui::Context) {
        if self.inspectors.open.is_empty() {
            return;
        }
        if self.inspectors.open.iter().any(|i| !i.gone) {
            ctx.request_repaint_after(REFRESH);
        }
        let at = self.beside_3d(ctx, SIZE);
        let raise = self.inspectors.raise.take();
        let mut n = 0.0;
        self.inspectors.open.retain(|entity| {
            let id = egui::Id::NULL.with(egui::IdSalt::new(("inspect", &entity.id)));
            let mut open = true;
            egui::Window::new(format!("Inspector - {}", entity.title))
                .id(id)
                .open(&mut open)
                .default_pos(at + egui::Vec2::splat(n * 24.0))
                .default_size(SIZE)
                .min_size(vec2(320.0, 240.0))
                .resizable(true)
                .show_dialog(ctx, |ui| rows(ui, entity));
            if raise.as_ref() == Some(&entity.id) {
                ctx.move_to_top(egui::LayerId::new(egui::Order::Middle, id));
            }
            n += 1.0;
            open
        });
    }
}

/// The type, then each section's rows in two columns, folded by its heading.
fn rows(ui: &mut egui::Ui, entity: &Inspected) {
    let grey = Color32::from_gray(0xaa);
    let line = if entity.gone { "This entity is no longer in the scene." } else { &entity.subtitle };
    ui.add(egui::Label::new(egui::RichText::new(line).color(grey)).wrap());
    ui.add_space(4.0);
    let (font, bold) = (qt::font(ui), qt::bold(ui));
    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().interact_size.y = 18.0;
        ui.spacing_mut().item_spacing.y = 3.0;
        let labels = entity.sections.iter().flat_map(|s| &s.1).map(|r| qt::text_width(ui, &r.0, &font));
        let first = labels.fold(130.0f32, f32::max).min(220.0);
        for (heading, rows) in &entity.sections {
            egui::CollapsingHeader::new(egui::RichText::new(*heading).font(bold.clone())).default_open(true).show(ui, |ui| {
                egui::Grid::new(*heading).num_columns(2).striped(true).min_col_width(first).show(ui, |ui| {
                    for (label, value) in rows {
                        ui.label(label);
                        // One line, the whole of it on hovering, selectable to copy.
                        let r = ui.add(egui::Label::new(value).selectable(true).truncate());
                        if !value.is_empty() {
                            r.on_hover_text(value);
                        }
                        ui.end_row();
                    }
                });
            });
        }
    });
}

//! The Scene Hierarchy's "Focus on" (`MainWindow.focus_on_object`,
//! `focus_on_bounds`) and "Inspect" (`editor/entity_inspector.py`): a live,
//! read-only list of an entity's public properties. Python's inspector asks
//! its plugins first; there are none here, so it is the built-in list.

use std::time::{Duration, Instant};

use egui::{vec2, Color32, Rect, RichText};
use fio_editor::ViewKind;
use fio_world::{Handle, ObjectRef, World};

use crate::qt::ShowDialog;
use crate::App;

/// How often an open inspector reads its entity again.
const REFRESH: Duration = Duration::from_millis(250);

/// An entity as the inspector shows it.
struct Shown {
    title: String,
    kind: String,
    pos: [f64; 3],
    rows: Vec<(String, String)>,
}

/// `generic_document(entity)`.
fn document(w: &World, h: Handle) -> Option<Shown> {
    let r = w.things.row(h)?;
    let props = &w.things.props[r];
    let text = |k: &str| props.get(k).filter(|v| v.truthy()).map(fio_entities::pyval::py_str);
    let mut rows: Vec<(String, String)> = props
        .iter()
        .filter(|(k, _)| !k.starts_with('_') && !matches!(&***k, "name" | "type" | "id"))
        .map(|(k, v)| (k.to_string(), if v.is_null() { String::new() } else { fio_entities::pyval::py_str(v) }))
        .collect();
    rows.sort();
    Some(Shown {
        title: text("name").unwrap_or_else(|| "Entity".into()),
        kind: text("type").unwrap_or_else(|| w.things.kind[r].to_string()),
        pos: w.things.pos[r].into(),
        rows,
    })
}

/// One open inspector.
pub(crate) struct Inspector {
    of: Handle,
    read: Option<Instant>,
    shown: Option<Shown>,
    gone: bool,
}

impl App {
    /// `SceneHierarchy.focus_on(targets)`: every view centred on them, the
    /// 3D view as it is turned.
    pub(crate) fn focus_on(&mut self, targets: &[ObjectRef]) {
        let Some((mid, radius)) = fio_app::hierarchy::focus_target(&self.ed.world, targets) else { return };
        if let [one] = targets {
            let name = fio_editor::link::fields(&self.ed.world, *one).and_then(|p| p.get("name")?.as_str()).unwrap_or("");
            self.ui.status = format!("Focused on {}", if name.is_empty() { "object" } else { name });
        }
        for (i, kind) in ViewKind::ALL.iter().enumerate() {
            let (a1, a2) = kind.axes();
            let v = &mut self.ui.views[i];
            v.center = [mid[a1], mid[a2]];
            let least = self.ui.view2d_least[i];
            if least > 0.0 {
                v.zoom = (f64::from(least) / (radius * 6.0)).clamp(0.05, 8.0);
            }
            // A view not shown yet is not to be framed on the map instead.
            self.ui.framed[i] = true;
        }
        let f = self.cam.forward();
        let back = (radius * 3.0).max(128.0);
        self.cam.pos = std::array::from_fn(|k| (mid[k] - f64::from(f[k]) * back) as f32);
        self.request_redraw();
    }

    /// `show_entity_inspector`: one window an entity.
    pub(crate) fn inspect(&mut self, h: Handle) {
        if !self.ui.inspectors.iter().any(|i| i.of == h) {
            self.ui.inspectors.push(Inspector { of: h, read: None, shown: None, gone: false });
        }
        self.request_redraw();
    }

    pub(crate) fn inspector_windows(&mut self, ctx: &egui::Context) {
        if self.ui.inspectors.is_empty() {
            return;
        }
        let mut list = std::mem::take(&mut self.ui.inspectors);
        let first = self.beside_3d(ctx, vec2(380.0, 460.0));
        let playing = self.playing();
        list.retain_mut(|i| {
            if !i.gone && i.read.is_none_or(|t| t.elapsed() >= REFRESH) {
                self.sim_home();
                i.read = Some(Instant::now());
                match document(&self.ed.world, i.of) {
                    Some(d) => i.shown = Some(d),
                    None => i.gone = true,
                }
            }
            if playing && !i.gone {
                ctx.request_repaint_after(REFRESH);
            }
            let mut open = true;
            let name = i.shown.as_ref().map_or("Entity", |s| &s.title);
            let step = i.of.slot as f32 % 6.0 * 24.0;
            egui::Window::new(format!("Inspector - {name}"))
                .id(egui::Id::unique(("inspector", i.of.slot, i.of.gen)))
                .open(&mut open)
                .order(egui::Order::Foreground)
                .default_pos(first + vec2(step, step))
                .default_size([380.0, 460.0])
                .min_size([320.0, 240.0])
                .show_dialog(ctx, |ui| {
                    let Some(s) = &i.shown else { return };
                    let line = if i.gone { "This entity is no longer in the scene." } else { &s.kind };
                    ui.label(RichText::new(line).color(Color32::from_gray(0xaa)));
                    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                        ui.label(RichText::new("Position").strong());
                        for (k, v) in ["x", "y", "z"].iter().zip(s.pos) {
                            row(ui, k, &format!("{v:.1}"));
                        }
                        ui.add_space(4.0);
                        ui.label(RichText::new("Properties").strong());
                        for (k, v) in &s.rows {
                            row(ui, k, v);
                        }
                    });
                });
            open
        });
        self.ui.inspectors = list;
    }
}

/// A property and its value, on one line; all of a long one on hover.
fn row(ui: &mut egui::Ui, k: &str, v: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), egui::Sense::hover());
    if !ui.is_rect_visible(r) {
        return;
    }
    let half = r.min.x + 158.0;
    ui.put(Rect::from_min_max(r.min + vec2(16.0, 0.0), egui::pos2(half, r.max.y)), left(k));
    ui.put(Rect::from_min_max(egui::pos2(half + 4.0, r.min.y), r.max), left(v)).on_hover_text(v);
}

fn left(s: &str) -> impl egui::Widget + '_ {
    move |ui: &mut egui::Ui| {
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| ui.add(egui::Label::new(s).truncate())).inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_inspector_lists_public_properties_and_focus_knows_sizes() {
        let cx = fio_entities::EntityContext::deterministic();
        let mut ed = fio_editor::Editor::new_map(fio_editor::default_registry(None), cx).unwrap();
        let fio_editor::Outcome::Placed(Ok(h)) = ed.apply(&fio_editor::Command::PlaceEntity {
            class: "Light".into(),
            view: ViewKind::Top,
            at: [64.0, 32.0],
        }) else {
            panic!("placed")
        };
        let d = document(&ed.world, h).unwrap();
        assert_eq!((d.pos[0], d.pos[2]), (64.0, 32.0));
        assert!(d.rows.iter().any(|r| r.0 == "intensity"));
        assert!(!d.rows.iter().any(|r| r.0 == "name" || r.0.starts_with('_')));
        assert!(d.rows.windows(2).all(|w| w[0].0 <= w[1].0));
        assert_eq!(fio_app::hierarchy::focus_target(&ed.world, &[ObjectRef::Thing(h)]).unwrap().1, 512.0);
    }
}

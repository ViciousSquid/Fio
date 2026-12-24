//! The Scene Hierarchy's right-click menu, drawn and run
//! (`SceneHierarchy.open_menu`; the entries are `fio_app::hierarchy_menu`).

use super::App;
use egui::Ui;
use fio_app::hierarchy_menu::{self as hm, Act, Entry};
use fio_editor::Command;
use fio_world::ObjectRef;

/// Not in the native editor yet (the disabled entries' tooltip).
const NOT_YET: &str = "Not in the native editor yet";

/// Draw the menu's `entries`, the orange strip along its top and green along
/// its submenus'; the chosen one, with a checkable entry's new tick.
pub(crate) fn draw(ui: &mut Ui, entries: &[Entry]) -> Option<(Act, bool)> {
    let chosen = lines(ui, entries);
    crate::qt::menu_strip(ui, crate::qt::MENU_STRIP);
    chosen
}

fn lines(ui: &mut Ui, entries: &[Entry]) -> Option<(Act, bool)> {
    let mut chosen = None;
    crate::qt::menu(ui);
    for e in entries {
        match e {
            Entry::Sep => {
                ui.separator();
            }
            Entry::Sub { label, entries } => {
                ui.menu_button(label.as_str(), |ui| {
                    if let Some(c) = lines(ui, entries) {
                        chosen = Some(c);
                    }
                    crate::qt::menu_strip(ui, crate::qt::SUBMENU_STRIP);
                });
            }
            Entry::Act {
                label,
                tip,
                enabled,
                checked,
                act,
            } => {
                let (resp, on) = match checked {
                    Some(c) => {
                        let mut on = *c;
                        let r = ui
                            .add_enabled_ui(*enabled, |ui| {
                                super::dock_ui::menu_check(ui, &mut on, label, "")
                            })
                            .inner;
                        (r, on)
                    }
                    None => (
                        ui.add_enabled(*enabled, egui::Button::new(label.as_str())),
                        true,
                    ),
                };
                // A tag's own circle at the end of its line.
                if let Act::Tag(Some(c)) = act {
                    if let Some([r, g, b]) = hm::tag_colour(c) {
                        super::ui_tag(ui.painter(), egui::pos2(ui.max_rect().right() - 10.0, resp.rect.center().y), 5.0, egui::Color32::from_rgb(r, g, b));
                    }
                }
                let resp = if !*enabled {
                    resp.on_disabled_hover_text(NOT_YET)
                } else if tip.is_empty() {
                    resp
                } else {
                    resp.on_hover_text(tip.as_str())
                };
                if resp.clicked() {
                    chosen = Some((act.clone(), on));
                    ui.close();
                }
            }
        }
    }
    chosen
}

impl App {
    /// Run the hierarchy menu's `a` on `targets` (the clicked rows).
    pub(crate) fn run_hierarchy_act(&mut self, targets: Vec<ObjectRef>, a: Act, checked: bool) {
        match &a {
            Act::Curve(a) => {
                if let Some(&ObjectRef::Brush(h)) = targets.first() {
                    self.run_curve_act(h, *a);
                }
            }
            Act::Focus => self.focus_on(&targets),
            Act::Inspect => {
                if let Some(&ObjectRef::Thing(h)) = targets.first() {
                    self.inspect(h);
                }
            }
            Act::SelectGroup { name, id } => {
                let members = crate::io_ui::resolve_group(&self.ed.world, name, id)
                    .map(|g| g.members)
                    .unwrap_or_default();
                self.edit(Command::Select(members));
            }
            Act::NewVisgroup => {
                let ids = hm::ids(&self.ed.world, &targets);
                if ids.is_empty() {
                    return;
                }
                let f = &mut self.ui.view_filters;
                let name = format!("Visgroup {}", f.visgroups.len() + 1);
                let i = f.add_visgroup(&name, ids);
                self.show_visgroup(Some(i), true);
            }
            Act::AddToVisgroup(i) => {
                let ids = hm::ids(&self.ed.world, &targets);
                let f = &mut self.ui.view_filters;
                if let Some(name) = f.visgroups.get(*i).map(|g| g.name.clone()) {
                    f.add_to_visgroup(*i, ids);
                    self.ui.status = format!("Added to visgroup '{name}'");
                }
            }
            Act::RemoveFromVisgroup(i) => {
                let ids = hm::ids(&self.ed.world, &targets);
                let f = &mut self.ui.view_filters;
                if let Some(name) = f.visgroups.get(*i).map(|g| g.name.clone()) {
                    f.remove_from_visgroup(*i, ids);
                    self.ui.status = format!("Removed from visgroup '{name}'");
                }
            }
            Act::ManageVisgroups(i) => self.show_visgroup(*i, false),
            Act::GroupDialog => self.open_group_dialog(targets),
            Act::Properties => {
                if let Some(&o) = targets.first() {
                    self.edit(Command::Select(vec![o]));
                }
                use fio_app::docks::DockId;
                self.ui.docks.set_visible(DockId::Properties, true);
                self.ui.console_tab = false;
                self.nav_put_by(true);
            }
            _ => {
                if let Some(c) = hm::command(&self.ed.world, &targets, &a, checked) {
                    self.edit(c);
                }
            }
        }
    }
}

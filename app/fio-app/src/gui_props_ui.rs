//! The property page's GUI rows (`fio_app::gui_props`): a brush's "GUI
//! Screens" group, Edit GUI... and a Zoom box per face painted tools/gui; a Prop's "GUI Screen:" row
//! (`property_editor.py::_add_gui_screen_widget`: the screen when the model
//! has several, Edit GUI..., the GUI / "none (dark in Play)" note) with its
//! Zoom box. Edit GUI... opens the GUI Editor (`gui_editor_ui.rs`).
//! props_ui.rs draws these on the General tab.

use crate::props_ui::{check, group_in, LABEL_W};
use crate::App;
use egui::{vec2, Color32, Sense};
use fio_app::gui_props::{self, OnScreen};
use fio_world::ObjectRef;

/// `_Style.group_box('#F08000')`'s orange.
const ORANGE: Color32 = Color32::from_rgb(0xF0, 0x80, 0x00);

impl App {
    /// The GUI rows of the page's object `o` (nothing for one without).
    pub(crate) fn gui_rows(&mut self, ui: &mut egui::Ui, o: ObjectRef) {
        let mut wanted: Option<(String, bool)> = None;
        let mut key: Option<(String, Option<&'static str>)> = None;
        let mut open: Option<String> = None;
        let mut flat: Flat = None;
        match o {
            ObjectRef::Brush(h) => {
                let Some(rec) = self.ed.world.brushes.record(h) else { return };
                let zooms = gui_props::brush_faces(rec);
                let faces = gui_props::painted_faces(rec);
                if faces.is_empty() {
                    return;
                }
                group_in(ui, "GUI Screens", ORANGE, |ui| {
                    for face in &faces {
                        let on = zooms.iter().find(|(f, _)| f == face).map(|z| z.1);
                        ui.horizontal(|ui| {
                            let (r, _) = ui.allocate_exact_size(vec2(LABEL_W, 24.0), Sense::hover());
                            crate::qt::label(ui, r, &format!("{face}:"), Color32::from_gray(0xdd));
                            if ui.button("Edit GUI...").on_hover_text(gui_props::EDIT_FACE_TIP).clicked() {
                                open = Some(face.clone());
                            }
                            if gui_props::on_screen_of(rec, face).is_some() {
                                return;
                            }
                            let resp = check(ui, "Zoom", on.unwrap_or(false), on.is_some());
                            if let Some(on) = on {
                                if resp.on_hover_text(gui_props::ZOOM_TIP).clicked() {
                                    wanted = Some((face.clone(), !on));
                                }
                            } else {
                                resp.on_hover_text("This face has no GUI yet: Edit GUI... makes one.");
                            }
                        });
                        if on.is_some() {
                            let screen = gui_props::on_screen_of(rec, face);
                            if screen.is_none() {
                                key_row(ui, face, gui_props::key_of(rec, face), &mut key);
                            }
                            screen_rows(ui, face, screen, &mut flat);
                        }
                    }
                });
            }
            ObjectRef::Thing(h) => {
                let Some(r) = self.ed.world.things.row(h) else { return };
                let names = self.gui_screens.model_screen_names(&self.ed.world.things.props[r]);
                if names.is_empty() {
                    return;
                }
                let screens = gui_props::prop_screens(&self.ed.world.things.props[r], &names);
                let keys: Vec<Option<String>> =
                    names.iter().map(|n| gui_props::key_of(&self.ed.world.things.props[r], n)).collect();
                let on_screens: Vec<Option<OnScreen>> =
                    names.iter().map(|n| gui_props::on_screen_of(&self.ed.world.things.props[r], n)).collect();
                let id = ui.make_persistent_id(("gui_screen", h.slot, h.gen));
                let mut pick = ui.data_mut(|d| *d.get_temp_mut_or_default::<usize>(id)).min(names.len() - 1);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(LABEL_W, 26.0), Sense::hover());
                    crate::qt::label(ui, r, "GUI Screen:", Color32::from_gray(0xdd));
                    if names.len() > 1 {
                        let labels: Vec<&str> = names.iter().map(String::as_str).collect();
                        let (r, _) = ui.allocate_exact_size(vec2(130.0, 26.0), Sense::hover());
                        crate::qt::combo(ui, r, id.with("combo"), &mut pick, &labels);
                    }
                    if ui.button("Edit GUI...").on_hover_text(gui_props::EDIT_GUI_TIP).clicked() {
                        open = Some(names[pick].clone());
                    }
                    let has = screens.iter().any(|(_, z)| z.is_some());
                    ui.label(if has { "GUI" } else { "none (dark in Play)" });
                    ui.add_space(12.0);
                    let (name, zoom) = &screens[pick];
                    if on_screens[pick].is_some() {
                        return;
                    }
                    let resp = check(ui, "Zoom", zoom.unwrap_or(false), zoom.is_some());
                    if zoom.is_some() {
                        if resp.on_hover_text(gui_props::ZOOM_TIP).clicked() {
                            wanted = Some((name.clone(), !zoom.unwrap_or(false)));
                        }
                    } else {
                        resp.on_hover_text("This screen has no GUI to zoom to (it is dark in Play).");
                    }
                });
                if screens[pick].1.is_some() {
                    if on_screens[pick].is_none() {
                        key_row(ui, &names[pick], keys[pick].clone(), &mut key);
                    }
                    screen_rows(ui, &names[pick], on_screens[pick].clone(), &mut flat);
                }
                ui.data_mut(|d| d.insert_temp(id, pick));
            }
        }
        if let Some((face, needs)) = key {
            if let Some(c) = gui_props::key_command(&self.ed.world, o, &face, needs) {
                self.cmds.push(c);
            }
        }
        if let Some((face, wanted)) = flat {
            if let Some(c) = gui_props::on_screen_command(&self.ed.world, o, &face, wanted.as_ref()) {
                self.cmds.push(c);
            }
        }
        if let Some(face) = open {
            self.open_gui_editor(o, &face);
        }
        if let Some((face, on)) = wanted {
            if let Some(c) = gui_props::zoom_command(&self.ed.world, o, &face, on) {
                self.cmds.push(c);
            }
        }
    }
}

/// "Requires key" and, when ticked, which: as a door's.
fn key_row(ui: &mut egui::Ui, face: &str, needs: Option<String>, wanted: &mut Option<(String, Option<&'static str>)>) {
    use fio_app::forms::KEYS;
    ui.horizontal(|ui| {
        ui.allocate_exact_size(vec2(LABEL_W, 24.0), Sense::hover());
        if check(ui, "Requires key", needs.is_some(), true).on_hover_text(gui_props::KEY_TIP).clicked() {
            *wanted = Some((face.to_string(), needs.is_none().then_some(KEYS[0].0)));
        }
        if let Some(name) = needs {
            let labels: Vec<&str> = KEYS.iter().map(|k| k.1).collect();
            let mut pick = KEYS.iter().position(|k| k.0 == name).unwrap_or(KEYS.len() - 1);
            let (r, _) = ui.allocate_exact_size(vec2(110.0, 24.0), Sense::hover());
            if crate::qt::combo(ui, r, ui.scope_id().with(("gui_key", face)), &mut pick, &labels) {
                *wanted = Some((face.to_string(), Some(KEYS[pick].0)));
            }
        }
    });
}

/// The face whose "On screen" rows changed, and to what (`None`: off).
type Flat = Option<(String, Option<OnScreen>)>;

/// "On screen" and, when ticked, where and how it is shown there.
fn screen_rows(ui: &mut egui::Ui, face: &str, held: Option<OnScreen>, wanted: &mut Flat) {
    let row = |ui: &mut egui::Ui, name: &str, body: &mut dyn FnMut(&mut egui::Ui)| {
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(LABEL_W, 24.0), Sense::hover());
            crate::qt::label(ui, r, name, Color32::from_gray(0xdd));
            body(ui);
        });
    };
    let mut now = held.clone();
    row(ui, "", &mut |ui| {
        if check(ui, "On screen", held.is_some(), true).on_hover_text(gui_props::ON_SCREEN_TIP).clicked() {
            now = match held {
                Some(_) => None,
                None => Some(OnScreen { place: 4, size: 50, opacity: 100, order: 0, pointer: false, escape: false, activator: false, at_start: true }),
            };
        }
    });
    if let (Some(s), true) = (&mut now, held.is_some()) {
        let id = ui.scope_id().with(("gui_on_screen", face));
        let field = |ui: &mut egui::Ui, w: f32| ui.allocate_exact_size(vec2(w, 24.0), Sense::hover());
        row(ui, "Place:", &mut |ui| {
            let (r, resp) = field(ui, 130.0);
            crate::qt::combo(ui, r, id.with("place"), &mut s.place, &gui_props::PLACES);
            resp.on_hover_text(gui_props::PLACE_TIP);
        });
        if !s.fills() {
            row(ui, "Height:", &mut |ui| {
                let (r, resp) = field(ui, 90.0);
                crate::qt::spin(ui, r, id.with("size"), &mut s.size, 2, 100, 5, " %");
                resp.on_hover_text(gui_props::SIZE_TIP);
            });
        }
        row(ui, "Background:", &mut |ui| {
            let (r, resp) = field(ui, 90.0);
            crate::qt::spin(ui, r, id.with("opacity"), &mut s.opacity, 0, 100, 5, " %");
            resp.on_hover_text(gui_props::OPACITY_TIP);
        });
        row(ui, "Order:", &mut |ui| {
            let (r, resp) = field(ui, 90.0);
            crate::qt::spin(ui, r, id.with("order"), &mut s.order, -999, 999, 1, "");
            resp.on_hover_text(gui_props::ORDER_TIP);
        });
        row(ui, "Seen by:", &mut |ui| {
            let (r, resp) = field(ui, 170.0);
            let mut pick = usize::from(s.activator);
            crate::qt::combo(ui, r, id.with("seen"), &mut pick, &["Every player", "Who showed it"]);
            s.activator = pick == 1;
            resp.on_hover_text(gui_props::SEEN_TIP);
        });
        let points = s.pointer;
        for (label, tip, on) in [
            ("Shown at the start", gui_props::START_TIP, &mut s.at_start),
            ("Takes the pointer", gui_props::POINTER_TIP, &mut s.pointer),
            ("In the pause menu", gui_props::ESCAPE_TIP, &mut s.escape),
        ] {
            if label == "In the pause menu" && !points {
                continue;
            }
            row(ui, "", &mut |ui| {
                if check(ui, label, *on, true).on_hover_text(tip).clicked() {
                    *on = !*on;
                }
            });
        }
    }
    if now != held {
        *wanted = Some((face.to_string(), now));
    }
}

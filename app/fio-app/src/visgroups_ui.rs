//! Visgroups & Cordon (`editor/visgroups_window.py`): Hammer's Visgroups and
//! Cordon tool in one window, opened from the toolbar's eye and View >
//! Visgroups / Cordon. Five tabs: User (named visgroups), Groups (brush
//! groups), Auto (the Filter menu's kinds), Sections (`sections.rs`, which
//! no file remembers) and Cordon. The rest is
//! `ViewFilters` state: it hides objects from the editor's views, never from
//! Play, and visgroups and the cordon are saved with the map (written back
//! by `App::write_view_filters` on the next sync). The padlock keeps the
//! window above the editor's other windows (`[Visgroups] always_on_top`).

use crate::qt;
use crate::qt::ShowDialog;
use crate::App;
use egui::{vec2, Color32, Id, Sense};
use fio_app::brush_groups;
use fio_app::filters::FILTERS;
use fio_editor::Command;
use fio_geometry::kinds;
use fio_json::Value;
use fio_world::{Handle, ObjectRef};

const TABS: [&str; 5] = ["User", "Groups", "Auto", "Sections", "Cordon"];
/// Python's 320, and room for the padlock beside the tabs.
const W: f32 = 350.0;
const ROW_H: f32 = 24.0;
const BUTTON_H: f32 = 30.0;
/// The lists' height: the window opens at Python's 320 x 560.
const LIST_H: f32 = 330.0;

/// The window's own state; the visgroups themselves are `ui.view_filters`.
#[derive(Default)]
pub(crate) struct VisgroupsWin {
    pub open: bool,
    tab: usize,
    /// The chosen visgroup (by its id, which survives reordering).
    current: Option<String>,
    /// A visgroup name being edited: (group id, text, focus asked).
    renaming: Option<(String, String, bool)>,
    /// The chosen brush group.
    brush_group: Option<String>,
    /// A brush group name being edited: (old, text, focus asked).
    group_renaming: Option<(String, String, bool)>,
    /// The chosen section, and the name of one being edited.
    section: Option<Handle>,
    section_renaming: Option<(Handle, String, bool)>,
    pub on_top: bool,
    /// Live member counts and the brush groups, rebuilt only when the world
    /// or the visgroups change: `(world revision, level_version)`.
    cache_key: Option<(u64, u64)>,
    counts: Vec<usize>,
    groups: Vec<(String, Vec<ObjectRef>)>,
    /// The group dialog, while open (`BrushGroupDialog`).
    group_dialog: Option<brush_groups::GroupDialog>,
}

impl App {
    pub(crate) fn toggle_visgroups(&mut self) {
        let open = !self.ui.visgroups.open;
        self.set_visgroups_open(open);
    }

    pub(crate) fn set_visgroups_open(&mut self, open: bool) {
        let w = &mut self.ui.visgroups;
        if open && !w.open {
            w.on_top = fio_app::settings::get_ini(
                &self.ui.settings.read_text(),
                "Visgroups",
                "always_on_top",
            )
            .and_then(|v| fio_app::settings::parse_bool(&v))
            .unwrap_or(false);
            w.cache_key = None;
        }
        w.open = open;
    }

    /// `show_visgroup(group, rename)`: Visgroups & Cordon open on its User
    /// tab with visgroup `i` chosen, its name ready to edit if `rename`.
    pub(crate) fn show_visgroup(&mut self, i: Option<usize>, rename: bool) {
        self.set_visgroups_open(true);
        let g = i.and_then(|i| self.ui.view_filters.visgroups.get(i));
        let w = &mut self.ui.visgroups;
        w.tab = 0;
        if let Some(g) = g {
            w.current = Some(g.id.clone());
            if rename {
                w.renaming = Some((g.id.clone(), g.name.clone(), false));
            }
        }
    }

    /// The window open on its Sections tab.
    #[cfg(test)]
    pub(crate) fn show_sections(&mut self) {
        self.set_visgroups_open(true);
        self.ui.visgroups.tab = 3;
    }

    /// The UUIDs of the selected brushes and entities.
    fn selection_ids(&self) -> Vec<String> {
        let w = &self.ed.world;
        self.ed
            .selection
            .iter()
            .filter_map(|&o| match o {
                ObjectRef::Brush(h) => w.brushes.row(h).map(|r| w.brushes.ids[r].to_string()),
                ObjectRef::Thing(h) => w.things.row(h).map(|r| w.things.ids[r].to_string()),
            })
            .filter(|i| !i.is_empty())
            .collect()
    }

    fn refresh_visgroups_cache(&mut self) {
        let key = (self.ed.revision, self.ui.view_filters.level_version);
        let w = &mut self.ui.visgroups;
        if w.cache_key == Some(key) {
            return;
        }
        w.cache_key = Some(key);
        let world = &self.ed.world;
        // `_member_count`: members still in the map.
        w.counts = self
            .ui
            .view_filters
            .visgroups
            .iter()
            .map(|g| {
                g.ids
                    .iter()
                    .filter(|i| world.lookup_id(i).is_some())
                    .count()
            })
            .collect();
        w.groups = brush_groups::groups(world);
    }

    /// The window, while open.
    pub(crate) fn visgroups_window(&mut self, ctx: &egui::Context) {
        self.group_dialog_window(ctx);
        if !self.ui.visgroups.open {
            return;
        }
        self.refresh_visgroups_cache();
        let mut open = true;
        let order = if self.ui.visgroups.on_top {
            egui::Order::Foreground
        } else {
            egui::Order::Middle
        };
        let at = self.beside_3d(ctx, vec2(W, 600.0));
        egui::Window::new("Visgroups & Cordon")
            .open(&mut open)
            .order(order)
            .default_pos(at)
            .default_width(W)
            .min_width(W)
            .resizable(true)
            .show_dialog(ctx, |ui| {
                // The tabs, with the padlock at their right (the window's
                // title bar already names it).
                let at = ui.cursor().min;
                let mut tab = self.ui.visgroups.tab;
                let h = qt::tab_bar(ui, at, sid("visgroups_tabs"), &TABS, &mut tab);
                self.ui.visgroups.tab = tab;
                ui.allocate_ui_with_layout(
                    vec2(ui.available_width(), h.max(30.0)),
                    egui::Layout::right_to_left(egui::Align::Center),
                    |ui| self.padlock(ui),
                );
                ui.add_space(4.0);
                match tab {
                    0 => self.visgroups_user_tab(ui),
                    1 => self.visgroups_groups_tab(ui),
                    2 => self.visgroups_auto_tab(ui),
                    3 => self.visgroups_sections_tab(ui),
                    _ => self.visgroups_cordon_tab(ui),
                }
            });
        if !open {
            self.ui.visgroups.open = false;
        }
    }

    /// The padlock: keep the window on top (`set_always_on_top`).
    fn padlock(&mut self, ui: &mut egui::Ui) {
        let (r, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
        let on = self.ui.visgroups.on_top;
        if padlock(ui, r, sid("visgroups_padlock"), on) {
            let on = !on;
            self.ui.visgroups.on_top = on;
            let _ = self.ui.settings.save_key(
                "Visgroups",
                "always_on_top",
                if on { "True" } else { "False" },
            );
        }
    }

    /// A row of buttons sharing the width; each `(text, tip, enabled)`.
    fn button_row(ui: &mut egui::Ui, buttons: &[(&str, &str, bool)]) -> Option<usize> {
        let mut hit = None;
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), BUTTON_H), Sense::hover());
        let n = buttons.len() as f32;
        let w = (r.width() - 6.0 * (n - 1.0)) / n;
        for (i, (text, tip, enabled)) in buttons.iter().enumerate() {
            let b = egui::Rect::from_min_size(
                r.min + vec2(i as f32 * (w + 6.0), 0.0),
                vec2(w, BUTTON_H),
            );
            let id = sid(("visgroups_button", *text));
            let resp = if *enabled {
                qt::button(ui, b, id, text, false)
            } else {
                ui.painter().rect_filled(b, 0.0, qt::p().field);
                ui.painter().text(
                    b.center(),
                    egui::Align2::CENTER_CENTER,
                    *text,
                    qt::font(ui),
                    Color32::from_gray(0x77),
                );
                ui.interact(b, id, Sense::hover())
            };
            if resp.on_hover_text(*tip).clicked() && *enabled {
                hit = Some(i);
            }
        }
        ui.add_space(4.0);
        hit
    }

    fn header(ui: &mut egui::Ui, cols: [&str; 2]) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
        let p = ui.painter();
        p.rect_filled(r, 0.0, Color32::from_rgb(0x33, 0x33, 0x33));
        let split = r.min.x + (r.width() - 70.0).max(120.0);
        p.text(
            r.left_center() + vec2(6.0, 0.0),
            egui::Align2::LEFT_CENTER,
            cols[0],
            qt::font(ui),
            Color32::WHITE,
        );
        p.text(
            egui::pos2(split + 6.0, r.center().y),
            egui::Align2::LEFT_CENTER,
            cols[1],
            qt::font(ui),
            Color32::WHITE,
        );
        p.line_segment(
            [egui::pos2(split, r.min.y), egui::pos2(split, r.max.y)],
            egui::Stroke::new(1.0, Color32::from_rgb(0x55, 0x55, 0x55)),
        );
        p.line_segment(
            [r.left_bottom(), r.right_bottom()],
            egui::Stroke::new(1.0, Color32::from_rgb(0x55, 0x55, 0x55)),
        );
    }

    // -- User tab ---------------------------------------------------------

    fn visgroups_user_tab(&mut self, ui: &mut egui::Ui) {
        Self::header(ui, ["Visgroup", "Objects"]);
        let list_h = LIST_H;
        let mut toggle = None;
        let mut rename_done = None;
        egui::ScrollArea::vertical()
            .id_salt("visgroups_user")
            .max_height(list_h)
            .min_scrolled_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let groups = &self.ui.view_filters.visgroups;
                let w = &mut self.ui.visgroups;
                for (i, g) in groups.iter().enumerate() {
                    let (r, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
                    let chosen = w.current.as_deref() == Some(g.id.as_str());
                    if chosen {
                        ui.painter().rect_filled(r, 0.0, qt::p().accent);
                    } else if resp.hovered() {
                        ui.painter()
                            .rect_filled(r, 0.0, Color32::from_rgb(0x3a, 0x3a, 0x3a));
                    }
                    let split = r.min.x + (r.width() - 70.0).max(120.0);
                    // The visibility box.
                    let mut shown = g.visible;
                    let cb = egui::Rect::from_min_size(r.min + vec2(4.0, 3.0), vec2(18.0, 18.0));
                    if qt::check(ui, cb, sid(("visgroup_shown", &g.id)), &mut shown, "").clicked() {
                        toggle = Some((i, shown));
                    }
                    let name_r = egui::Rect::from_min_max(
                        egui::pos2(cb.max.x + 8.0, r.min.y),
                        egui::pos2(split - 4.0, r.max.y),
                    );
                    match &mut w.renaming {
                        Some((id, text, focused)) if *id == g.id => {
                            let te = ui.put(
                                name_r,
                                egui::TextEdit::singleline(text).id(sid("visgroup_rename")),
                            );
                            if !*focused {
                                te.request_focus();
                                *focused = true;
                            }
                            if te.lost_focus() {
                                let keep = !ui.input(|i| i.key_pressed(egui::Key::Escape));
                                rename_done = Some((i, keep.then(|| text.clone())));
                            }
                        }
                        _ => {
                            let colour = if chosen { Color32::BLACK } else { qt::p().text };
                            ui.painter().text(
                                name_r.left_center(),
                                egui::Align2::LEFT_CENTER,
                                &g.name,
                                qt::font(ui),
                                colour,
                            );
                        }
                    }
                    let count = w.counts.get(i).copied().unwrap_or(0);
                    let colour = if chosen { Color32::BLACK } else { qt::p().text };
                    ui.painter().text(
                        egui::pos2(split + 6.0, r.center().y),
                        egui::Align2::LEFT_CENTER,
                        count.to_string(),
                        qt::font(ui),
                        colour,
                    );
                    // The UUID an I/O connection targeting the group stores.
                    let resp = resp.on_hover_text(format!(
                        "Group ID: {}\nI/O can target this group: every member receives the input.",
                        g.id
                    ));
                    if resp.clicked() {
                        w.current = Some(g.id.clone());
                    }
                    if resp.double_clicked() {
                        w.renaming = Some((g.id.clone(), g.name.clone(), false));
                    }
                }
            });
        let f = &mut self.ui.view_filters;
        if let Some((i, shown)) = toggle {
            f.set_visgroup_visible(i, shown);
        }
        if let Some((i, name)) = rename_done {
            if let Some(name) = name {
                f.rename_visgroup(i, &name);
            }
            self.ui.visgroups.renaming = None;
        }

        let current = self
            .ui
            .visgroups
            .current
            .as_deref()
            .and_then(|id| self.ui.view_filters.visgroup_by_id(id));
        let has_group = current.is_some();
        let has_selection = !self.ed.selection.is_empty();
        ui.add_space(6.0);
        if Self::button_row(
            ui,
            &[(
                "New from Selection",
                "Make a visgroup of the selected objects",
                has_selection,
            )],
        )
        .is_some()
        {
            let ids = self.selection_ids();
            let f = &mut self.ui.view_filters;
            let name = format!("Visgroup {}", f.visgroups.len() + 1);
            let i = f.add_visgroup(&name, ids);
            self.ui.visgroups.current = Some(f.visgroups[i].id.clone());
        }
        match Self::button_row(
            ui,
            &[
                (
                    "Add Selection",
                    "Put the selected objects in this visgroup",
                    has_group && has_selection,
                ),
                (
                    "Remove Selection",
                    "Take the selected objects out of this visgroup",
                    has_group && has_selection,
                ),
            ],
        ) {
            Some(0) => {
                let ids = self.selection_ids();
                self.ui.view_filters.add_to_visgroup(current.unwrap(), ids);
            }
            Some(_) => {
                let ids = self.selection_ids();
                self.ui
                    .view_filters
                    .remove_from_visgroup(current.unwrap(), ids);
            }
            None => {}
        }
        match Self::button_row(
            ui,
            &[
                (
                    "Select Members",
                    "Select every object in this visgroup",
                    has_group,
                ),
                (
                    "Delete",
                    "Delete this visgroup (its objects stay)",
                    has_group,
                ),
            ],
        ) {
            Some(0) => {
                let g = &self.ui.view_filters.visgroups[current.unwrap()];
                let world = &self.ed.world;
                // Brushes, then entities, in scene order (`select_members`).
                let mut members: Vec<ObjectRef> =
                    g.ids.iter().filter_map(|i| world.lookup_id(i)).collect();
                members.sort_by_key(|&o| match o {
                    ObjectRef::Brush(h) => (0, world.brushes.row(h).unwrap_or(0)),
                    ObjectRef::Thing(h) => (1, world.things.row(h).unwrap_or(0)),
                });
                self.ed.set_selection(members);
            }
            Some(_) => {
                self.ui.view_filters.remove_visgroup(current.unwrap());
                self.ui.visgroups.current = None;
            }
            None => {}
        }
    }

    // -- Groups tab -------------------------------------------------------

    fn visgroups_groups_tab(&mut self, ui: &mut egui::Ui) {
        Self::header(ui, ["Group / Member", "Members"]);
        let list_h = LIST_H;
        let mut pick = None;
        let mut rename_done = None;
        egui::ScrollArea::vertical()
            .id_salt("visgroups_groups")
            .max_height(list_h)
            .min_scrolled_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let w = &mut self.ui.visgroups;
                for (gi, (name, members)) in w.groups.iter().enumerate() {
                    let (r, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
                    let chosen = w.brush_group.as_deref() == Some(name.as_str());
                    if chosen {
                        ui.painter().rect_filled(r, 0.0, qt::p().accent);
                    }
                    let split = r.min.x + (r.width() - 70.0).max(120.0);
                    let [cr, cg, cb] = brush_groups::PALETTE[gi % brush_groups::PALETTE.len()];
                    let colour = if chosen {
                        Color32::BLACK
                    } else {
                        Color32::from_rgb(cr, cg, cb)
                    };
                    let name_r = egui::Rect::from_min_max(
                        r.min + vec2(6.0, 0.0),
                        egui::pos2(split - 4.0, r.max.y),
                    );
                    match &mut w.group_renaming {
                        Some((old, text, focused)) if old == name => {
                            let te = ui.put(
                                name_r,
                                egui::TextEdit::singleline(text).id(sid("brush_group_rename")),
                            );
                            if !*focused {
                                te.request_focus();
                                *focused = true;
                            }
                            if te.lost_focus() {
                                let keep = !ui.input(|i| i.key_pressed(egui::Key::Escape));
                                rename_done = Some((old.clone(), keep.then(|| text.clone())));
                            }
                        }
                        _ => {
                            ui.painter().text(
                                name_r.left_center(),
                                egui::Align2::LEFT_CENTER,
                                name,
                                qt::font(ui),
                                colour,
                            );
                        }
                    }
                    ui.painter().text(
                        egui::pos2(split + 6.0, r.center().y),
                        egui::Align2::LEFT_CENTER,
                        members.len().to_string(),
                        qt::font(ui),
                        if chosen { Color32::BLACK } else { qt::p().text },
                    );
                    if resp.clicked() {
                        w.brush_group = Some(name.clone());
                    }
                    if resp.double_clicked() {
                        w.group_renaming = Some((name.clone(), name.clone(), false));
                    }
                    for &m in members {
                        let (r, resp) = ui
                            .allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
                        if resp.hovered() {
                            ui.painter()
                                .rect_filled(r, 0.0, Color32::from_rgb(0x3a, 0x3a, 0x3a));
                        }
                        let label = crate::ui::object_label(&self.ed, m);
                        ui.painter().text(
                            r.left_center() + vec2(24.0, 0.0),
                            egui::Align2::LEFT_CENTER,
                            label,
                            qt::font(ui),
                            qt::p().text,
                        );
                        if resp.clicked() {
                            w.brush_group = Some(name.clone());
                        }
                        if resp.double_clicked() {
                            pick = Some(m);
                        }
                    }
                }
            });
        if let Some(m) = pick {
            self.ed.set_selection([m]);
        }
        if let Some((old, new)) = rename_done {
            self.ui.visgroups.group_renaming = None;
            if let Some(new) = new {
                if let Some(c) = brush_groups::rename(&self.ed.world, &old, &new) {
                    self.edit_now(c);
                    self.ui.visgroups.brush_group = Some(new.trim().to_string());
                }
            }
        }

        let current = self
            .ui
            .visgroups
            .brush_group
            .clone()
            .filter(|n| self.ui.visgroups.groups.iter().any(|(g, _)| g == n));
        let members = current
            .as_ref()
            .and_then(|n| self.ui.visgroups.groups.iter().find(|(g, _)| g == n))
            .map(|(_, m)| m.clone())
            .unwrap_or_default();
        let has = current.is_some();
        ui.add_space(6.0);
        let selection = self.ed.selection.clone();
        if Self::button_row(ui, &[("Group Selection...", "Attach the selected brushes and entities to one another: they always move together in the editor (and brushes in Play)", true)]).is_some() && !selection.is_empty() {
            self.open_group_dialog(selection);
        }
        match Self::button_row(
            ui,
            &[
                (
                    "Select Members",
                    "Select every brush and entity in this group",
                    has,
                ),
                (
                    "Edit...",
                    "Rename this group, or add and remove members",
                    has,
                ),
            ],
        ) {
            Some(0) => self.ed.set_selection(members.iter().copied()),
            Some(1) if !members.is_empty() => self.open_group_dialog(members.clone()),
            _ => {}
        }
        if Self::button_row(
            ui,
            &[(
                "Ungroup",
                "Dissolve this group (its members stay, detached)",
                has,
            )],
        )
        .is_some()
        {
            if let Some(c) = brush_groups::set_group(&self.ed.world, &members, "", "Ungroup") {
                self.edit_now(c);
            }
        }
    }

    // -- The group dialog (editor/brush_group_dialog.py) -------------------

    /// `open_brush_group_dialog(objects)`: Add to Group... / Edit Group...
    pub(crate) fn open_group_dialog(&mut self, chosen: Vec<ObjectRef>) {
        self.ui.visgroups.group_dialog =
            Some(brush_groups::GroupDialog::new(&self.ed.world, chosen));
    }

    /// The dialog, while open: "Group", 340 x 380, as Qt draws it.
    fn group_dialog_window(&mut self, ctx: &egui::Context) {
        let Some(mut d) = self.ui.visgroups.group_dialog.take() else {
            return;
        };
        let world = &self.ed.world;
        let mut open = true;
        let mut answer: Option<bool> = None; // Some(true): OK, Some(false): Ungroup
        let mut close = false;
        egui::Window::new("Group")
            .id(sid("brush_group_dialog"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .fixed_size(vec2(340.0, 380.0))
            .default_pos(ctx.content_rect().center() - vec2(340.0, 380.0) * 0.5)
            .show_dialog(ctx, |ui| {
                let text = |ui: &mut egui::Ui, t: &str, c: Color32| {
                    let (r, _) = ui.allocate_exact_size(
                        vec2(ui.available_width(), ROW_H - 4.0),
                        Sense::hover(),
                    );
                    ui.painter().text(
                        r.left_center(),
                        egui::Align2::LEFT_CENTER,
                        t,
                        qt::font(ui),
                        c,
                    );
                };
                text(ui, "Group name:", qt::p().text);
                // The editable combo box: the name, and the groups to join.
                ui.horizontal(|ui| {
                    let w = ui.available_width() - 28.0;
                    ui.add(
                        egui::TextEdit::singleline(&mut d.name)
                            .id(sid("brush_group_name"))
                            .desired_width(w),
                    )
                    .on_hover_text("Type a new name, or pick a group to join");
                    let drop = ui.menu_button("    ", |ui| {
                        crate::qt::menu(ui);
                        for (name, _) in brush_groups::groups(world) {
                            if ui.button(&name).clicked() {
                                d.name = name;
                                ui.close();
                            }
                        }
                    });
                    // The combo box's arrow, as qt::combo paints it.
                    qt::chevron(
                        ui,
                        drop.response.rect.center() - vec2(4.0, 0.0),
                        12.0,
                        false,
                        qt::p().dim,
                    );
                });
                d.refresh(world);
                let (hint, red) = d.hint(world);
                let colour = if red {
                    Color32::from_rgb(0xff, 0x6b, 0x6b)
                } else {
                    Color32::from_gray(0xaa)
                };
                ui.add(egui::Label::new(egui::RichText::new(hint).color(colour)).wrap());
                ui.add_space(4.0);
                text(
                    ui,
                    "Members of the group (untick to take one out):",
                    qt::p().text,
                );
                let list_h = (ui.available_height() - BUTTON_H - 16.0).max(80.0);
                let frame = egui::Frame::new()
                    .fill(qt::p().field)
                    .stroke(egui::Stroke::new(1.0, Color32::from_gray(0x55)))
                    .inner_margin(3.0);
                frame.show(ui, |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("brush_group_members")
                        .max_height(list_h)
                        .min_scrolled_height(list_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            for i in 0..d.listed.len() {
                                let (r, _) = ui.allocate_exact_size(
                                    vec2(ui.available_width(), ROW_H),
                                    Sense::hover(),
                                );
                                let label = crate::ui::object_label(&self.ed, d.listed[i]);
                                let mut on = d.ticked[i];
                                if qt::check(ui, r, sid(("brush_group_member", i)), &mut on, &label)
                                    .clicked()
                                {
                                    d.ticked[i] = on;
                                    d.refused = false;
                                }
                            }
                        });
                });
                ui.add_space(6.0);
                // Ungroup (the destructive role) on the left; OK, Cancel.
                let (r, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), BUTTON_H), Sense::hover());
                let bw = 80.0;
                let ungroup = egui::Rect::from_min_size(r.min, vec2(bw, BUTTON_H));
                if d.editing.is_empty() {
                    ui.painter().rect_filled(ungroup, 0.0, qt::p().field);
                    ui.painter().text(
                        ungroup.center(),
                        egui::Align2::CENTER_CENTER,
                        "Ungroup",
                        qt::font(ui),
                        Color32::from_gray(0x77),
                    );
                } else if qt::button(ui, ungroup, sid("brush_group_ungroup"), "Ungroup", false)
                    .on_hover_text("Dissolve this group: its members stay, detached")
                    .clicked()
                {
                    answer = Some(false);
                }
                let cancel = egui::Rect::from_min_size(
                    egui::pos2(r.max.x - bw, r.min.y),
                    vec2(bw, BUTTON_H),
                );
                let ok = cancel.translate(vec2(-(bw + 6.0), 0.0));
                if qt::button(ui, ok, sid("brush_group_ok"), "OK", true).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Enter))
                {
                    answer = Some(true);
                }
                if qt::button(ui, cancel, sid("brush_group_cancel"), "Cancel", false).clicked()
                    || ui.input(|i| i.key_pressed(egui::Key::Escape))
                {
                    close = true;
                }
            });
        let command = match answer {
            // `accept()` refuses a second mover: the hint says so, in red.
            Some(true) if !d.allowed(&self.ed.world) => {
                d.refused = true;
                None
            }
            Some(true) => {
                close = true;
                d.apply(&self.ed.world)
            }
            Some(false) => {
                close = true;
                d.ungroup(&self.ed.world)
            }
            None => None,
        };
        if open && !close {
            self.ui.visgroups.group_dialog = Some(d);
        }
        if let Some(c) = command {
            self.edit_now(c);
            self.ui.visgroups.cache_key = None;
        }
    }

    // -- Auto tab ---------------------------------------------------------

    fn visgroups_auto_tab(&mut self, ui: &mut egui::Ui) {
        let list_h = LIST_H + 2.0 * (BUTTON_H + 4.0);
        egui::ScrollArea::vertical()
            .id_salt("visgroups_auto")
            .max_height(list_h)
            .min_scrolled_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (g, (_, label)) in FILTERS.iter().enumerate() {
                    let (r, _) = ui.allocate_exact_size(
                        vec2(ui.available_width(), ROW_H + 2.0),
                        Sense::hover(),
                    );
                    let mut shown = self.ui.view_filters.shows(g as u8);
                    // The Filter menu's own setter, so the menu ticks follow.
                    if qt::check(ui, r, sid(("visgroups_auto", g)), &mut shown, label).clicked() {
                        self.ui.view_filters.set_shown(g as u8, shown);
                    }
                }
            });
        ui.add_space(6.0);
        if Self::button_row(ui, &[("Show All", "Show every kind of object", true)]).is_some() {
            self.ui.view_filters.show_all();
        }
    }

    // -- Sections tab -----------------------------------------------------

    fn visgroups_sections_tab(&mut self, ui: &mut egui::Ui) {
        self.ui.sections.count();
        Self::header(ui, ["Section", "Objects"]);
        // Room for what is set of the chosen one.
        let list_h = LIST_H - 3.0 * ROW_H - 6.0;
        let playing = self.playing();
        let mut toggle = None;
        let mut rename_done = None;
        egui::ScrollArea::vertical()
            .id_salt("visgroups_sections")
            .max_height(list_h)
            .min_scrolled_height(list_h)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let w = &mut self.ui.visgroups;
                for s in self.ui.sections.rows() {
                    let (r, resp) =
                        ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::click());
                    let chosen = w.section == Some(s.brush);
                    if chosen {
                        ui.painter().rect_filled(r, 0.0, qt::p().accent);
                    } else if resp.hovered() {
                        ui.painter()
                            .rect_filled(r, 0.0, Color32::from_rgb(0x3a, 0x3a, 0x3a));
                    }
                    let split = r.min.x + (r.width() - 70.0).max(120.0);
                    let mut shown = s.shown;
                    let cb = egui::Rect::from_min_size(r.min + vec2(4.0, 3.0), vec2(18.0, 18.0));
                    if qt::check(ui, cb, sid(("section_shown", s.brush)), &mut shown, "").clicked()
                    {
                        toggle = Some((s.brush, shown));
                    }
                    let name_r = egui::Rect::from_min_max(
                        egui::pos2(cb.max.x + 8.0, r.min.y),
                        egui::pos2(split - 4.0, r.max.y),
                    );
                    let colour = if chosen { Color32::BLACK } else { qt::p().text };
                    match &mut w.section_renaming {
                        Some((h, text, focused)) if *h == s.brush => {
                            let te = ui.put(
                                name_r,
                                egui::TextEdit::singleline(text).id(sid("section_rename")),
                            );
                            if !*focused {
                                te.request_focus();
                                *focused = true;
                            }
                            if te.lost_focus() {
                                let keep = !ui.input(|i| i.key_pressed(egui::Key::Escape));
                                rename_done = Some((s.brush, keep.then(|| text.clone())));
                            }
                        }
                        _ => {
                            ui.painter().text(
                                name_r.left_center(),
                                egui::Align2::LEFT_CENTER,
                                &s.name,
                                qt::font(ui),
                                colour,
                            );
                        }
                    }
                    ui.painter().text(
                        egui::pos2(split + 6.0, r.center().y),
                        egui::Align2::LEFT_CENTER,
                        (s.brushes + s.things).to_string(),
                        qt::font(ui),
                        colour,
                    );
                    let resp = resp.on_hover_text(
                        "The tick shows or hides the section in the editor only.\n\
                         I/O can target it: TurnOn, TurnOff and Toggle.",
                    );
                    if resp.clicked() {
                        w.section = Some(s.brush);
                    }
                    if resp.double_clicked() {
                        w.section_renaming = Some((s.brush, s.name.clone(), false));
                    }
                }
            });
        if let Some((h, shown)) = toggle {
            if playing {
                self.ui.status = "Stop Play to show or hide a section".into();
            } else {
                self.ui.sections.show(h, shown);
            }
        }
        if let Some((h, name)) = rename_done {
            self.ui.visgroups.section_renaming = None;
            if let Some(name) = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) {
                self.edit_now(set_field(h, "name", name.into()));
            }
        }

        let chosen = self.ui.visgroups.section;
        let current = self
            .ui
            .sections
            .rows()
            .iter()
            .find(|s| Some(s.brush) == chosen);
        let current = current.cloned();
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
        let says = match &current {
            Some(s) => {
                let brushes = if s.brushes == 1 { "brush" } else { "brushes" };
                let things = if s.things == 1 { "thing" } else { "things" };
                format!("{} {brushes}, {} {things}", s.brushes, s.things)
            }
            None if self.ui.sections.rows().is_empty() => {
                "Select a box brush round a part of the map".into()
            }
            None => String::new(),
        };
        ui.painter().text(
            r.left_center() + vec2(6.0, 0.0),
            egui::Align2::LEFT_CENTER,
            says,
            qt::font(ui),
            qt::p().text,
        );
        let ticks = [
            (
                kinds::SECTION_ON,
                "On at start",
                "Whether the section is there when Play starts",
                current.as_ref().map(|s| s.at_start),
            ),
            (
                kinds::SECTION_AUTO,
                "Only while a player is inside",
                "On while a player is inside the box, off when nobody is",
                current.as_ref().map(|s| s.auto),
            ),
        ];
        for (key, text, tip, is) in ticks {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
            let (Some(mut on), Some(h)) = (is, chosen) else {
                continue;
            };
            let box_r = r.translate(vec2(4.0, 0.0));
            let resp = qt::check(ui, box_r, sid(("section_tick", key)), &mut on, text);
            if resp.on_hover_text(tip).clicked() {
                self.edit_now(set_field(h, key, Value::Bool(on)));
            }
        }

        let has = current.is_some();
        // The selected brushes that are none yet.
        let plain: Vec<Handle> = (self.ed.selection.iter())
            .filter_map(|&o| match o {
                ObjectRef::Brush(h) => Some(h),
                ObjectRef::Thing(_) => None,
            })
            .filter(|&h| {
                let rec = self.ed.world.brushes.record(h);
                rec.is_some_and(|r| !kinds::is_section(r))
            })
            .collect();
        ui.add_space(6.0);
        if Self::button_row(
            ui,
            &[(
                "New from Selection",
                "Make the selected box brush a section: everything it touches belongs to it",
                !plain.is_empty(),
            )],
        )
        .is_some()
        {
            self.ui.visgroups.section = plain.first().copied();
            self.edit_now(Command::ToggleSections(plain));
        }
        match Self::button_row(
            ui,
            &[
                ("Select", "Select the section's box in the views", has),
                (
                    "Select Members",
                    "Select every object that belongs to this section",
                    has && !playing,
                ),
            ],
        ) {
            Some(0) => self.ed.set_selection(chosen.map(ObjectRef::Brush)),
            Some(_) => {
                let members = chosen.map(|h| self.ui.sections.members(h));
                self.ed.set_selection(members.unwrap_or_default());
            }
            None => {}
        }
        match Self::button_row(
            ui,
            &[
                (
                    "Make Plain Brush",
                    "Turn this section back into a plain brush (what belongs to it stays)",
                    has,
                ),
                ("Show All", "Show every section in the editor", !playing),
            ],
        ) {
            Some(0) => {
                self.edit_now(Command::ToggleSections(chosen.into_iter().collect()));
                self.ui.visgroups.section = None;
            }
            Some(_) => self.ui.sections.show_all(),
            None => {}
        }
    }

    // -- Cordon tab -------------------------------------------------------

    fn visgroups_cordon_tab(&mut self, ui: &mut egui::Ui) {
        let c = self.ui.view_filters.cordon.clone();
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
        let mut on = c.enabled;
        if qt::check(
            ui,
            r,
            sid("cordon_on"),
            &mut on,
            "Cordon on: show only what is inside the box",
        )
        .clicked()
        {
            self.ui.view_filters.set_cordon(Some(on), None, None);
        }
        ui.add_space(6.0);
        let (mut lo, mut hi) = (c.lo, c.hi);
        let mut edited = false;
        let label_w = 40.0;
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        let col_w = (r.width() - label_w) / 3.0;
        for (i, axis) in ["X", "Y", "Z"].iter().enumerate() {
            let x = r.min.x + label_w + col_w * (i as f32 + 0.5);
            ui.painter().text(
                egui::pos2(x, r.center().y),
                egui::Align2::CENTER_CENTER,
                *axis,
                qt::font(ui),
                qt::p().text,
            );
        }
        for (row, (label, v)) in [("Min", &mut lo), ("Max", &mut hi)].into_iter().enumerate() {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
            ui.painter().text(
                r.left_center(),
                egui::Align2::LEFT_CENTER,
                label,
                qt::font(ui),
                qt::p().text,
            );
            for (i, value) in v.iter_mut().enumerate() {
                let s = egui::Rect::from_min_size(
                    egui::pos2(r.min.x + label_w + col_w * i as f32, r.min.y + 1.0),
                    vec2(col_w - 4.0, 28.0),
                );
                // QDoubleSpinBox: +-1e6, no decimals, step 16.
                let mut n = value.round() as i64;
                let before = n;
                qt::spin(
                    ui,
                    s,
                    sid(("cordon", row, i)),
                    &mut n,
                    -1_000_000,
                    1_000_000,
                    16,
                    "",
                );
                if n != before {
                    *value = n as f64;
                    edited = true;
                }
            }
            ui.add_space(4.0);
        }
        if edited {
            // `_on_cordon_edited`: the box (ordered) and the tick as shown.
            self.ui
                .view_filters
                .set_cordon(Some(on), Some(lo), Some(hi));
        }
        ui.add_space(6.0);
        if Self::button_row(
            ui,
            &[(
                "Set from Selection",
                "Fit the cordon round the selected objects",
                true,
            )],
        )
        .is_some()
        {
            self.cordon_from_selection();
        }
    }

    /// `cordon_from_selection`: fit the cordon round the selection and turn
    /// it on.
    pub(crate) fn cordon_from_selection(&mut self) {
        let w = &self.ed.world;
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let mut any = false;
        for &o in &self.ed.selection {
            let (l, h) = match o {
                ObjectRef::Brush(b) => match w.brushes.row(b) {
                    Some(r) => fio_editor::pick::brush_bounds(&w.brushes.records[r]),
                    None => continue,
                },
                ObjectRef::Thing(t) => match w.things.row(t) {
                    Some(r) => {
                        let p = w.things.pos[r];
                        ([p.x, p.y, p.z], [p.x, p.y, p.z])
                    }
                    None => continue,
                },
            };
            any = true;
            for i in 0..3 {
                lo[i] = lo[i].min(l[i]);
                hi[i] = hi[i].max(h[i]);
            }
        }
        if !any {
            self.ui.status = "Select something to cordon off".into();
            return;
        }
        self.ui
            .view_filters
            .set_cordon(Some(true), Some(lo), Some(hi));
    }
}

fn set_field(brush: Handle, key: &str, value: Value) -> Command {
    let key = key.to_string();
    Command::SetBrushField { brush, key, value }
}

/// A window's padlock at `r`, on or off; whether it was clicked.
pub(crate) fn padlock(ui: &mut egui::Ui, r: egui::Rect, id: Id, on: bool) -> bool {
    let q = qt::p();
    let resp = ui.interact(r, id, Sense::click());
    let fill = match (on, resp.hovered()) {
        (true, _) => Color32::from_rgb(0xF0, 0x80, 0x00),
        (false, true) => Color32::from_rgb(0x44, 0x44, 0x44),
        (false, false) => Color32::from_rgb(0x33, 0x33, 0x33),
    };
    let p = ui.painter();
    p.rect_filled(r, 0.0, fill);
    p.rect_stroke(
        r,
        0.0,
        egui::Stroke::new(
            1.0,
            if on {
                fill
            } else {
                Color32::from_rgb(0x55, 0x55, 0x55)
            },
        ),
        egui::StrokeKind::Inside,
    );
    // A padlock: the shackle over the body.
    let c = r.center();
    let ink = if on { Color32::WHITE } else { q.text };
    p.rect_filled(
        egui::Rect::from_center_size(c + vec2(0.0, 3.0), vec2(14.0, 10.0)),
        1.0,
        ink,
    );
    p.circle_stroke(c + vec2(0.0, -2.0), 4.5, egui::Stroke::new(2.0, ink));
    resp.on_hover_text("Keep this window on top of everything")
        .clicked()
}

fn sid(salt: impl std::hash::Hash + std::fmt::Debug) -> Id {
    Id::NULL.with(egui::IdSalt::new(salt))
}

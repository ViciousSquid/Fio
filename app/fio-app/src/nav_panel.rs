//! The Navigation tab beside Properties and Console: the meshes, the
//! patrols and mover paths, what could be better, and what is chosen.
//! Expanded over the Asset Browser, all of it side by side.

use egui::{pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, Ui};
use fio_editor::paths::{PathEdit, PathKind};
use fio_json::Value;
use fio_nav::{LinkKind, Users};
use fio_world::ObjectRef;

use crate::nav_bar::{Button, BUTTON, DIM, ON, RED};
use crate::nav_draw::tone;
use crate::nav_edit::{key_rows, kind_rows, one_way_rows};
use crate::nav_ui::{count, path_colour, rgb, Net, On, NOTE, Pick, Record, Shape, PORTAL};
use crate::{qt, App};

const ROW: f32 = 32.0;
const HEAD: Color32 = Color32::from_rgb(0xF0, 0x80, 0x00);
const LINE: Color32 = Color32::from_rgb(0x26, 0x2C, 0x38);
const CHOSEN: Color32 = Color32::from_rgb(0x3B, 0x2A, 0x14);

fn small(ui: &Ui) -> FontId {
    let f = qt::font(ui);
    FontId::new(f.size - 1.0, f.family)
}

pub(crate) fn heading(ui: &mut Ui, text: &str) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 29.0), Sense::hover());
    let f = qt::font(ui);
    ui.painter().text(
        pos2(r.min.x + 8.0, r.min.y + 17.0),
        Align2::LEFT_CENTER,
        text,
        f,
        HEAD,
    );
}

/// A row of a list with its line under it.
fn row(ui: &mut Ui, chosen: bool, sense: Sense) -> (Rect, egui::Response) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), sense);
    let p = ui.painter();
    if chosen {
        p.rect_filled(r, 0.0, CHOSEN);
        p.rect_filled(Rect::from_min_size(r.min, vec2(3.0, ROW)), 0.0, ON);
    } else if resp.hovered() {
        p.rect_filled(r, 0.0, LINE);
    }
    p.hline(r.x_range(), r.max.y - 0.5, Stroke::new(1.0, LINE));
    (r, resp)
}

/// The sign of a net: a square of a mesh's colour, a patrol's diamond, a
/// mover path's square with a line either side.
pub(crate) fn sign(p: &egui::Painter, at: egui::Pos2, shape: Shape, c: Color32) {
    match shape {
        Shape::Round => {
            p.rect_filled(Rect::from_center_size(at, vec2(16.0, 16.0)), 2.0, c);
        }
        Shape::Diamond => {
            let q = [
                vec2(0.0, -7.0),
                vec2(7.0, 0.0),
                vec2(0.0, 7.0),
                vec2(-7.0, 0.0),
            ]
            .map(|v| at + v);
            p.add(egui::Shape::convex_polygon(q.to_vec(), c, Stroke::NONE));
        }
        Shape::Square => {
            p.hline(at.x - 8.0..=at.x + 8.0, at.y, Stroke::new(2.0, c));
            p.rect_filled(Rect::from_center_size(at, vec2(10.0, 10.0)), 0.0, c);
        }
    }
}

/// Shown, or not.
fn eye(p: &egui::Painter, at: egui::Pos2, on: bool) {
    let c = if on { qt::p().text } else { DIM };
    p.circle_stroke(at, 5.5, Stroke::new(1.3, c));
    if on {
        p.circle_filled(at, 2.8, c);
    }
}

/// Text cut to `room` with dots.
fn cut_text(ui: &Ui, at: egui::Pos2, room: f32, text: &str, f: FontId, c: Color32) -> Rect {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), f, c);
    job.wrap = egui::text::TextWrapping::truncate_at_width(room.max(8.0));
    let g = ui.painter().layout_job(job);
    let r = Rect::from_min_size(pos2(at.x, at.y - g.size().y * 0.5), g.size());
    ui.painter().galley(r.min, g, c);
    r
}

/// A property's row: its name, and the rest for its value.
fn value(ui: &mut Ui, name: &str, show: impl FnOnce(&mut Ui)) {
    let (r, _) = row(ui, false, Sense::hover());
    let lead = 92.0f32.min(r.width() * 0.36);
    cut_text(
        ui,
        pos2(r.min.x + 8.0, r.center().y),
        lead,
        &format!("{name}:"),
        qt::font(ui),
        DIM,
    );
    let inner = Rect::from_min_max(
        pos2(r.min.x + 8.0 + lead + 8.0, r.min.y),
        pos2(r.max.x - 6.0, r.max.y),
    );
    // (On its own: a value too wide for its row does not widen the column.)
    let ui = &mut ui.new_child(
        egui::UiBuilder::new()
            .max_rect(inner)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    ui.set_clip_rect(ui.clip_rect().intersect(inner.expand2(vec2(2.0, 0.0))));
    ui.spacing_mut().item_spacing.x = 6.0;
    ui.spacing_mut().interact_size.y = 24.0;
    ui.spacing_mut().button_padding = vec2(8.0, 2.0);
    show(ui);
}

fn plain(ui: &mut Ui, text: impl Into<String>) {
    ui.add(egui::Label::new(text.into()).truncate());
}

fn dim(ui: &mut Ui, text: impl Into<String>) {
    ui.add(egui::Label::new(RichText::new(text.into()).color(DIM)).truncate());
}

/// A button that opens a list, with a small triangle.
fn drop_button(ui: &mut Ui, text: &str, rows: impl FnOnce(&mut Ui) -> bool) {
    let r = ui.menu_button(format!("{text}     "), |ui| {
        qt::menu(ui);
        rows(ui)
    });
    let r = r.response.rect;
    let c = pos2(r.max.x - 13.0, r.center().y);
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            c + vec2(-4.5, -2.5),
            c + vec2(4.5, -2.5),
            c + vec2(0.0, 3.0),
        ],
        qt::p().text,
        Stroke::NONE,
    ));
}

fn uuid(ui: &mut Ui, id: &str) {
    let f = small(ui);
    value(ui, "UUID", |ui| {
        let hit = ui
            .add(
                egui::Label::new(RichText::new(id).font(f))
                    .truncate()
                    .sense(Sense::click()),
            )
            .on_hover_text("Click to copy");
        if hit.clicked() {
            ui.ctx().copy_text(id.into());
        }
    });
}

/// Small buttons in a row: the one clicked. `red`:
/// the last one deletes.
fn buttons(ui: &mut Ui, words: &[&str], red: bool) -> Option<usize> {
    ui.add_space(4.0);
    let mut hit = None;
    let left = ui.cursor().min.x + 8.0;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        ui.add_space(left - ui.cursor().min.x);
        for (i, w) in words.iter().enumerate() {
            let last = red && i + 1 == words.len();
            let b = Button {
                text: w,
                high: 24.0,
                fill: if last { RED } else { BUTTON },
                ink: if last { Color32::WHITE } else { qt::p().text },
                ..Default::default()
            };
            let (r, _) = ui.allocate_exact_size(vec2(b.wide(ui), b.high), Sense::hover());
            if b.show(ui, r, ui.scope_id().with(("nav-button", *w)))
                .clicked()
            {
                hit = Some(i);
            }
        }
    });
    hit
}

pub(crate) const PROMOTE_TIP: &str = "Make this an ordinary mesh: it is saved with the map as it is, and no scout makes it anew or replaces it. Changing it by hand does the same\nFor example: the scouted mesh is good but for one door. Promote it, and put the door right yourself";
const HEAT_TIP: &str = "While you play, Fio counts how often each link is walked, by monsters\n\
    and by players. Busy links are drawn yellow, then red. Save the map to keep it.\n\
    Routes stay as they are. A map or a game's code can ask for it.\n\
    Example: a LogicState reads busiest:1, the busiest place there is.";

impl App {
    /// Expand and Shrink for the title bar: what the button says, while
    /// there is an Asset Browser to expand over.
    pub(crate) fn nav_expand_word(&self) -> Option<&'static str> {
        let docks = &self.ui.docks;
        (self.expands() && docks.expands_over().is_some()).then_some(if docks.navigation.on {
            "Shrink"
        } else {
            "Expand"
        })
    }

    /// The button in the title bar, its right edge at `at`: whether it is
    /// clicked, and its left edge.
    pub(crate) fn nav_expand_button(&mut self, ui: &Ui, at: egui::Pos2, word: &str) -> (bool, f32) {
        let f = small(ui);
        let w = qt::text_width(ui, word, &f) + 34.0;
        let r = Rect::from_min_size(pos2(at.x - w, at.y - 11.0), vec2(w, 22.0));
        let resp = ui.interact(r, ui.scope_id().with("nav-expand"), Sense::click());
        #[cfg(test)]
        self.ui.nav.places.insert("expand".into(), r);
        let p = ui.painter();
        p.rect_filled(
            r,
            2.0,
            if resp.hovered() {
                qt::p().accent_hover
            } else {
                ON
            },
        );
        // Two arrows apart, or towards each other.
        let c = pos2(r.min.x + 16.0, at.y);
        let out = word == "Expand";
        for side in [-1.0f32, 1.0] {
            let (tip, tail) = if out { (8.0, 2.0) } else { (2.0, 8.0) };
            let d = if out { side } else { -side };
            let pen = Stroke::new(1.5, Color32::WHITE);
            let q = pos2(c.x + side * tip, c.y);
            p.line_segment([q, pos2(c.x + side * tail, c.y)], pen);
            p.line_segment([q, q + vec2(-3.0 * d, -3.0)], pen);
            p.line_segment([q, q + vec2(-3.0 * d, 3.0)], pen);
        }
        p.text(
            pos2(r.min.x + 28.0, at.y),
            Align2::LEFT_CENTER,
            word,
            f,
            Color32::WHITE,
        );
        let tip = if out {
            "Over the Asset Browser as well"
        } else {
            "Back beside the Asset Browser"
        };
        (resp.on_hover_text(tip).clicked(), r.min.x)
    }

    pub(crate) fn nav_expand(&mut self) {
        self.ui.docks.navigation.on = !self.ui.docks.navigation.on;
        self.save_layout();
        // The views change size: they stay where they are.
        self.request_redraw();
    }

    /// What is in front there can have the Asset Browser's room: Navigation,
    /// or the page of a LogicSwap.
    fn expands(&self) -> bool {
        !self.playing() && (self.ui.nav.tab || self.swap_in_front())
    }

    /// Whether it is to have it now.
    pub(crate) fn wide_page(&self) -> bool {
        let docks = &self.ui.docks;
        docks.navigation.on
            && self.expands()
            && docks.is_showing(fio_app::docks::DockId::Properties)
    }

    /// Before the docks are laid out: it is expanded only while it is the
    /// tab in front. A view does not change its size under a button that is
    /// `held`: the click that selects a LogicSwap ends first.
    pub(crate) fn nav_size(&mut self, held: bool) {
        if !held {
            self.ui.docks.expanded = self.wide_page();
        }
    }

    /// The tab's page.
    pub(crate) fn nav_page(&mut self, ui: &mut Ui, page: Rect) {
        self.ui.nav.open = true;
        let now = ui.input(|i| i.time);
        self.nav_refresh(now, &ui.ctx().clone());
        let w = page.width();
        let column = |app: &mut App,
                      ui: &mut Ui,
                      x: f32,
                      w: f32,
                      name: &str,
                      show: &mut dyn FnMut(&mut App, &mut Ui)| {
            let r = Rect::from_min_size(
                pos2(page.min.x + x, page.min.y - 4.0),
                vec2(w, page.height() + 4.0),
            );
            ui.scope_builder(egui::UiBuilder::new().max_rect(r).id_salt(name), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(name)
                    .auto_shrink(false)
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                        show(app, ui);
                        ui.add_space(8.0);
                    });
            });
        };
        if w >= 900.0 {
            // As wide as they need, the rest between the other two.
            let third = (w * 0.32).min(400.0);
            column(self, ui, 0.0, 270.0, "nets", &mut |a, ui| a.nav_nets(ui));
            column(
                self,
                ui,
                285.0,
                w - 285.0 - third - 15.0,
                "advice",
                &mut |a, ui| a.nav_advice(ui, true),
            );
            column(self, ui, w - third, third, "chosen", &mut |a, ui| {
                a.nav_chosen(ui)
            });
        } else if w >= 460.0 && page.height() < w * 1.2 {
            let first = (w * 0.35).clamp(200.0, 240.0);
            column(self, ui, 0.0, first, "nets", &mut |a, ui| a.nav_nets(ui));
            column(
                self,
                ui,
                first + 12.0,
                w - first - 12.0,
                "advice",
                &mut |a, ui| a.nav_beside(ui),
            );
        } else {
            // Narrow, or tall: one under the other.
            column(self, ui, 0.0, w, "all", &mut |a, ui| {
                let first = a.nav_guiding() && a.ui.nav.picked.is_empty();
                if first {
                    a.nav_advice(ui, false);
                }
                a.nav_nets(ui);
                if first {
                    a.nav_chosen(ui);
                } else {
                    a.nav_beside(ui);
                }
            });
        }
    }

    /// Where there is one column for both: what is chosen in place of the
    /// suggestions.
    fn nav_beside(&mut self, ui: &mut Ui) {
        let nav = &self.ui.nav;
        if (!nav.picked.is_empty() || nav.route.is_some()) && !nav.guide {
            self.nav_chosen(ui);
        } else if matches!(nav.on, Some(On::Path(..))) && !nav.guide {
            self.nav_chosen(ui);
            self.nav_advice(ui, false);
        } else {
            self.nav_advice(ui, false);
            self.nav_chosen(ui);
        }
    }

    fn nav_nets(&mut self, ui: &mut Ui) {
        let nets: Vec<Net> = self.ui.nav.nets.clone();
        let kind = |n: &Net| match &n.on {
            On::Mesh(_) => None,
            On::Path(k, _) => Some(*k),
        };
        for (title, which, new, tip) in [
            ("Meshes", None, "+ New mesh", ""),
            (
                "Patrols",
                Some(PathKind::Patrol),
                "+ New patrol",
                "Select a monster first to give it the patrol",
            ),
            (
                "Mover paths",
                Some(PathKind::Mover),
                "+ New mover path",
                "Select a mover first to give it the path",
            ),
        ] {
            heading(ui, title);
            for net in nets.iter().filter(|n| kind(n) == which) {
                self.nav_net_row(ui, net);
            }
            let (r, resp) = row(ui, false, Sense::click());
            ui.painter().text(
                pos2(r.min.x + 8.0, r.center().y),
                Align2::LEFT_CENTER,
                new,
                qt::font(ui),
                DIM,
            );
            let resp = if tip.is_empty() {
                resp
            } else {
                resp.on_hover_text(tip)
            };
            if resp.clicked() {
                match which {
                    None => self.nav_new_mesh(),
                    Some(k) => self.nav_new_path(k),
                }
            }
        }
    }

    fn nav_net_row(&mut self, ui: &mut Ui, net: &Net) {
        let mine = self.ui.nav.on.as_ref() == Some(&net.on);
        let (r, resp) = row(ui, mine, Sense::click());
        #[cfg(test)]
        self.ui.nav.places.insert(format!("row {}", net.name), r);
        let y = r.center().y;
        let see = ui.interact(
            Rect::from_min_max(pos2(r.max.x - 28.0, r.min.y), r.max),
            ui.scope_id().with(("nav-eye", &net.on)),
            Sense::click(),
        );
        sign(ui.painter(), pos2(r.min.x + 16.0, y), net.shape, net.colour);
        eye(ui.painter(), pos2(r.max.x - 14.0, y), net.visible);
        let n = count(
            net.dots.len(),
            if net.shape == Shape::Round {
                "node"
            } else {
                "stop"
            },
        );
        let f = small(ui);
        let nw = qt::text_width(ui, &n, &f);
        ui.painter()
            .text(pos2(r.max.x - 28.0, y), Align2::RIGHT_CENTER, &n, f, DIM);
        cut_text(
            ui,
            pos2(r.min.x + 32.0, y),
            r.width() - 32.0 - 34.0 - nw,
            &net.name,
            qt::font(ui),
            qt::p().text,
        );
        if see
            .on_hover_text(if net.visible {
                "Hide it in the views"
            } else {
                "Show it in the views"
            })
            .clicked()
        {
            match &net.on {
                On::Mesh(id) => {
                    self.nav_edit("Show mesh", 0, |nav| {
                        nav.mesh_mut(id).map(|m| m.visible = !m.visible).is_some()
                    });
                }
                On::Path(_, id) => {
                    let hidden = &mut self.ui.nav.hidden;
                    if !hidden.remove(id) {
                        hidden.insert(id.clone());
                    }
                    self.ui.nav.stale();
                }
            }
        } else if resp.clicked() {
            let was = mine;
            self.nav_edit_on(net.on.clone());
            self.ui.nav.picked.clear();
            // The note would be over it.
            self.ui.nav.quiet |= matches!(net.on, On::Path(..));
            // A patrol or path is somewhere: go there. (A mesh is all over.)
            if matches!(net.on, On::Path(..)) && !was || resp.double_clicked() {
                let places: Vec<_> = net.dots.iter().map(|d| d.pos).collect();
                self.nav_frame(&places, 420.0);
            }
        }
    }

    /// The suggestions: each with its button when there is room (`every`).
    fn nav_advice(&mut self, ui: &mut Ui, every: bool) {
        if self.nav_guiding() {
            return self.nav_guide_page(ui);
        }
        let advice = self.ui.nav.advice.clone();
        heading(ui, &format!("Suggestions ({})", advice.len()));
        self.nav_next_line(ui);
        for (i, s) in advice.iter().enumerate() {
            let chosen = i == self.ui.nav.at && !self.ui.nav.quiet;
            let (r, resp) = row(ui, chosen, Sense::click());
            let y = r.center().y;
            ui.painter()
                .circle_filled(pos2(r.min.x + 14.0, y), 6.0, tone(s.tone));
            let mut x = r.max.x - 8.0;
            let mut button = |ui: &Ui, text: &str, on: bool| {
                let b = Button {
                    text,
                    high: 24.0,
                    fill: if on { ON } else { BUTTON },
                    ink: if on { Color32::WHITE } else { qt::p().text },
                    ..Default::default()
                };
                let w = b.wide(ui);
                let at = Rect::from_min_size(pos2(x - w, y - 12.0), vec2(w, 24.0));
                x -= w + 8.0;
                b.show(ui, at, ui.scope_id().with(("nav-do", &s.key, text)))
                    .clicked()
            };
            if every && chosen && button(ui, "Ignore", false) {
                self.nav_ignore(i);
            }
            if !s.button.is_empty() && (every || chosen) && button(ui, s.button, chosen) {
                self.nav_take(i);
            }
            cut_text(
                ui,
                pos2(r.min.x + 28.0, y),
                x - r.min.x - 28.0,
                &s.title,
                qt::font(ui),
                qt::p().text,
            );
            if resp.on_hover_text(&s.title).clicked() {
                self.nav_tell(i);
            }
        }
    }

    /// What is chosen: a node, a link, several; else the mesh or path.
    fn nav_chosen(&mut self, ui: &mut Ui) {
        ui.push_id("nav-chosen", |ui| {
            if let Some(found) = self.ui.nav.route.clone() {
                self.nav_route_rows(ui, found);
            }
            let doc = self.nav_doc();
            let nav = &self.ui.nav;
            let mesh = match &nav.on {
                Some(On::Mesh(id)) => doc.mesh(id),
                _ => None,
            };
            match (mesh, &nav.picked.clone()[..]) {
                (Some(m), []) => self.nav_mesh_rows(ui, m),
                (Some(m), [Pick::Dot(id)]) => self.nav_node_rows(ui, m, id),
                (Some(m), [Pick::Line(id)]) => self.nav_link_rows(ui, m, id),
                (None, [Pick::Dot(id)]) => self.nav_stop_rows(ui, id),
                (None, [Pick::Line(id)]) => self.nav_leg_rows(ui, id),
                (None, []) => self.nav_path_rows(ui),
                (_, many) => {
                    let n = many.iter().filter(|p| matches!(p, Pick::Dot(_))).count();
                    let mut said = Vec::new();
                    if n > 0 {
                        said.push(count(n, if mesh.is_some() { "node" } else { "stop" }));
                    }
                    if many.len() > n {
                        said.push(count(many.len() - n, "link"));
                    }
                    heading(ui, &format!("Selected: {}", said.join(", ")));
                    if buttons(ui, &["Delete"], true).is_some() {
                        self.nav_delete();
                    }
                }
            }
        });
    }

    fn nav_route_rows(&mut self, ui: &mut Ui, found: Option<fio_nav::Route>) {
        heading(ui, "Test route");
        match found {
            None => value(ui, "Way", |ui| plain(ui, "There is none")),
            Some(r) => {
                value(ui, "Way", |ui| {
                    plain(
                        ui,
                        format!("{:.0} units, {}", r.length, count(r.links.len(), "link")),
                    )
                });
                if !r.needs.is_empty() {
                    value(ui, "Needs", |ui| plain(ui, r.needs.join(", ")));
                }
            }
        }
        if buttons(ui, &["Clear"], false).is_some() {
            self.ui.nav.route = None;
            self.ui.nav.ends.clear();
        }
    }

    /// A name typed: put when Enter is pressed or the field is left.
    fn nav_name(&mut self, ui: &mut Ui, whose: &str, now: &str, hint: &str) -> Option<String> {
        let mut out = None;
        value(ui, "Name", |ui| {
            let mut text = match &self.ui.nav.typing {
                Some((id, t)) if id == whose => t.clone(),
                _ => now.to_string(),
            };
            let resp = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .hint_text(hint)
                    .desired_width(ui.available_width().min(220.0)),
            );
            if resp.changed() {
                self.ui.nav.typing = Some((whose.into(), text.clone()));
            }
            if resp.lost_focus() {
                self.ui.nav.typing = None;
                out = Some(text.trim().to_string()).filter(|t| t != now);
            }
        });
        out
    }

    fn nav_mesh_rows(&mut self, ui: &mut Ui, m: &fio_nav::Mesh) {
        heading(ui, "Selected mesh");
        self.nav_scouted_rows(ui, m);
        let mut to = m.clone();
        if let Some(name) = self
            .nav_name(ui, &m.id, &m.name, "")
            .filter(|n| !n.is_empty())
        {
            to.name = name;
        }
        value(ui, "Colour", |ui| {
            let (r, resp) = ui.allocate_exact_size(
                vec2(170.0f32.min(ui.available_width()), 20.0),
                Sense::click(),
            );
            ui.painter().rect_filled(r, 0.0, rgb(m.colour));
            qt::colour_popup(&resp, &mut to.colour);
        });
        value(ui, "Used by", |ui| {
            egui::ComboBox::from_id_salt("users")
                .selected_text(m.used_by.label())
                .show_ui(ui, |ui| {
                    for u in Users::ALL {
                        ui.selectable_value(&mut to.used_by, u, u.label());
                    }
                });
        });
        value(ui, "Body size", |ui| {
            let narrow = ui.available_width() < 262.0;
            if narrow {
                (
                    ui.spacing_mut().interact_size.x,
                    ui.spacing_mut().button_padding.x,
                ) = (30.0, 4.0);
            }
            let size = |ui: &mut Ui, v: &mut f64, lo: f64, word: &str| {
                ui.add(
                    egui::DragValue::new(v)
                        .range(lo..=1024.0)
                        .speed(1.0)
                        .max_decimals(0),
                );
                plain(ui, word);
            };
            size(ui, &mut to.wide, 8.0, if narrow { "wide" } else { "wide," });
            size(
                ui,
                &mut to.tall,
                8.0,
                if narrow {
                    "tall, step"
                } else {
                    "tall, steps up"
                },
            );
            size(ui, &mut to.step_up, 0.0, "");
        });
        value(ui, "Heat map", |ui| {
            ui.checkbox(&mut to.learns, "Learn the busy ways")
                .on_hover_text(HEAT_TIP);
        });
        uuid(ui, &m.id);
        if to != *m {
            // Held changes (a colour being chosen, a number dragged) are one
            // step.
            let run = if ui.input(|i| i.pointer.any_pressed()) {
                self.nav_run()
            } else {
                0x4e41_0000_0000 + self.ui.nav.runs
            };
            self.nav_edit("Change mesh", run, |nav| {
                nav.mesh_mut(&m.id).map(|at| *at = to).is_some()
            });
        }
        if m.is_warm() && buttons(ui, &["Forget heat map"], false).is_some() {
            if let Some(place) = self.nav_map_key() {
                self.ui.nav.heat.remove(&place);
            }
            self.nav_edit("Forget heat map", 0, |nav| {
                nav.mesh_mut(&m.id).is_some_and(fio_nav::Mesh::forget)
            });
        }
        if buttons(ui, &["Record", "Delete mesh"], true).is_some_and(|b| {
            if b == 0 {
                self.nav_record(Record::Mesh(m.id.clone()));
            }
            b == 1
        }) {
            self.nav_edit("Delete mesh", 0, |nav| {
                let had = nav.meshes.len();
                nav.meshes.retain(|o| o.id != m.id);
                nav.meshes.len() != had
            });
        }
    }

    /// Whether a scout made it, and what to do about that.
    fn nav_scouted_rows(&mut self, ui: &mut Ui, m: &fio_nav::Mesh) {
        if m.scouted {
            value(ui, "Mark", |ui| {
                ui.label("Scouted").on_hover_text("A scout made this mesh, and it is made anew when the map has changed");
            });
            let promote = ui.button("Promote").on_hover_text(PROMOTE_TIP);
            #[cfg(test)]
            self.ui.nav.places.insert("promote".into(), promote.rect);
            if promote.clicked() {
                self.nav_promote(&m.id);
            }
        } else if self.nav_map_since(m) {
            ui.label(egui::RichText::new("The map has changed since this was made").color(NOTE));
            let again = ui.button("Scout again").on_hover_text("Send a scout over the map as it is now. What it makes is a second mesh beside this one, to compare: this one stays as it is\nFor example: you built another room, and want to see how a scout would link it");
            #[cfg(test)]
            self.ui.nav.places.insert("scout again".into(), again.rect);
            if again.clicked() {
                self.nav_scout_beside(m.flies());
            }
        }
    }

    /// A scouted mesh is an ordinary one from now on.
    pub(crate) fn nav_promote(&mut self, id: &str) {
        let mut name = String::new();
        if self.nav_edit("Promote mesh", 0, |nav| {
            let Some(m) = nav.mesh_mut(id).filter(|m| m.scouted) else { return false };
            m.scouted = false;
            name.clone_from(&m.name);
            true
        }) {
            self.ui.status = format!("{name} is an ordinary mesh now");
        }
    }

    /// How a node is spoken of: its name, or its number in the mesh.
    fn nav_node_name(&self, m: &fio_nav::Mesh, id: &str) -> String {
        match m.nodes.iter().position(|n| n.id == id) {
            Some(i) if m.nodes[i].name.is_empty() => format!("Node {}", i + 1),
            Some(i) => m.nodes[i].name.clone(),
            None => String::new(),
        }
    }

    fn nav_node_rows(&mut self, ui: &mut Ui, m: &fio_nav::Mesh, id: &str) {
        let Some(n) = m.node(id) else { return };
        heading(ui, "Selected node");
        let hint = self.nav_node_name(m, id);
        if let Some(name) = self.nav_name(ui, id, &n.name, &hint) {
            self.mesh_edit("Name node", 0, |m| m.node_mut(id).map(|n| n.name = name));
        }
        value(ui, "Mesh", |ui| {
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
            ui.painter().rect_filled(r, 2.0, rgb(m.colour));
            plain(ui, &m.name);
        });
        let links: Vec<&fio_nav::Link> =
            m.links.iter().filter(|l| l.a == id || l.b == id).collect();
        value(ui, "Links", |ui| {
            plain(ui, links.len().to_string());
            let kinds: Vec<String> = links
                .iter()
                .map(|l| l.kind.label().to_lowercase())
                .collect();
            dim(ui, kinds.join(", "));
        });
        if self.ui.nav.volumes && !m.flies() {
            let scene = self.nav_scene_shown();
            let volume = scene.turning(n.foot().middle(m.tall));
            let mut up = n.up;
            value(ui, "Gravity", |ui| {
                drop_button(ui, &crate::nav_edit::pull_word(n.up), |ui| crate::nav_edit::gravity_rows(ui, &mut up));
                let place = volume.map_or("in no gravity volume".to_string(), |v| format!("in {}", v.name));
                dim(ui, if scene.holds(m, n) { place } else if scene.waits(m, n) { format!("{place}, waits for it to turn") } else { format!("{place}, which holds nobody here") });
            });
            if up != n.up {
                // Onto what is the floor then, if there is one.
                match scene.turned(m, n.foot(), up) {
                    Some(to) => {
                        self.mesh_edit("Turn node over", 0, |m| m.node_mut(id).map(|n| (n.pos, n.up) = (to.at, to.up)));
                    }
                    None => self.ui.status = format!("Navigation: there is no floor for it with gravity {}", crate::nav_edit::pull_word(up).to_lowercase()),
                }
            }
        }
        if m.flies() {
            value(ui, "Open air", |ui| {
                plain(ui, if n.air > 0.0 { format!("{:.0} units round it", n.air) } else { "none to spare".into() });
            });
        }
        value(ui, "Open", |ui| {
            let mut on = n.on;
            let word = if on {
                "Routes go by it"
            } else {
                "No route goes by it"
            };
            if ui.checkbox(&mut on, word).changed() {
                self.mesh_edit("Turn node on or off", 0, |m| {
                    m.node_mut(id).map(|n| n.on = on)
                });
            }
        });
        uuid(ui, id);
        if buttons(ui, &["Delete"], true).is_some() {
            self.nav_delete();
        }
    }

    fn nav_link_rows(&mut self, ui: &mut Ui, m: &fio_nav::Mesh, id: &str) {
        let Some(l) = m.link(id) else { return };
        let mut to = l.clone();
        if l.kind == LinkKind::Portal {
            self.nav_portal_rows(ui, m, l);
            return;
        }
        heading(ui, "Selected link");
        value(ui, "From", |ui| {
            plain(ui, self.nav_node_name(m, &l.a));
            dim(ui, "to");
            plain(ui, self.nav_node_name(m, &l.b));
        });
        value(ui, "Kind", |ui| {
            drop_button(ui, l.kind.label(), |ui| kind_rows(ui, &mut to));
            if let Some(o) = self.nav_object_name(&l.object) {
                dim(ui, "through");
                plain(ui, o);
            }
        });
        if l.kind == LinkKind::Mover {
            self.nav_lift_rows(ui, &l.object);
        }
        value(ui, "Direction", |ui| {
            let way = if l.one_way { "One way" } else { "Both ways" };
            drop_button(ui, way, |ui| one_way_rows(ui, &mut to));
        });
        let keys = self.nav_keys();
        value(ui, "Needs", |ui| {
            let word = if l.needs.is_empty() {
                "Nothing"
            } else {
                &l.needs
            };
            drop_button(ui, word, |ui| key_rows(ui, &mut to, &keys));
        });
        uuid(ui, id);
        self.nav_put_link(to);
        match buttons(ui, &["Swap ends", "Split", "Delete"], true) {
            Some(0) => {
                self.mesh_edit("Swap ends", 0, |m| {
                    fio_editor::navigation::swap_ends(m, id).then_some(())
                });
            }
            Some(1) => {
                if let Some(at) = self.nav_middle(&Pick::Line(id.into())) {
                    self.nav_split(id, at, 0);
                }
            }
            Some(_) => {
                self.nav_delete();
            }
            None => {}
        }
    }

    /// Where a lift goes, and what has it come.
    fn nav_lift_rows(&mut self, ui: &mut Ui, id: &str) {
        let scene = self.nav_scene();
        let Some(lift) = scene.solid(id).and_then(|s| s.service.clone()) else {
            return;
        };
        value(ui, "Floors", |ui| plain(ui, lift.floors()));
        value(ui, "Called by", |ui| {
            let mut all = lift.callers();
            if lift.runs {
                all.insert(0, "nobody: it goes by itself".into());
            }
            if all.is_empty() {
                ui.colored_label(crate::nav_ui::TROUBLE, "Nothing calls this lift")
                    .on_hover_text("Nobody can ride it.\nFor example, wire a button beside it to its input\nMoveToPathNode, with the name of a PathNode where it stops.");
                return;
            }
            ui.vertical(|ui| {
                let more = all.len().saturating_sub(6);
                for words in all.iter().take(6) {
                    plain(ui, words.clone());
                }
                if more > 0 {
                    dim(ui, format!("and {more} more"));
                }
            });
        });
        if !lift.runs && !lift.calls.is_empty() {
            value(ui, "Ridden by", |ui| {
                let words = RichText::new("monsters with Calls lifts on").color(DIM);
                ui.add(egui::Label::new(words).truncate())
                    .on_hover_text("Calls lifts is on a monster's AI page.");
            });
        }
    }

    fn nav_portal_rows(&mut self, ui: &mut Ui, m: &fio_nav::Mesh, l: &fio_nav::Link) {
        heading(ui, "Selected portal link");
        let known = fio_nav::scene::portal_link(&fio_nav::scene::portals_of(&self.ed.world), l);
        match &known {
            Some(k) => {
                value(ui, "Goes", |ui| {
                    ui.colored_label(PORTAL, &k.from.1);
                    dim(ui, "to");
                    ui.colored_label(PORTAL, &k.to.1);
                });
                value(ui, "Direction", |ui| {
                    plain(
                        ui,
                        format!(
                            "Same as the portal: {}",
                            if k.both_ways { "both ways" } else { "one way" }
                        ),
                    )
                });
                value(ui, "Open", |ui| {
                    let (r, _) = ui.allocate_exact_size(vec2(12.0, 16.0), Sense::hover());
                    ui.painter().circle_filled(
                        r.center(),
                        5.0,
                        if k.open {
                            Color32::from_rgb(0x43, 0xA0, 0x47)
                        } else {
                            DIM
                        },
                    );
                    plain(
                        ui,
                        if k.open {
                            "While both portals are on"
                        } else {
                            "Not now: one of the portals is off"
                        },
                    );
                });
                let fits: Vec<String> = self
                    .nav_doc()
                    .meshes
                    .iter()
                    .filter(|m| k.fits(m))
                    .map(|m| m.name.clone())
                    .collect();
                value(ui, "Fits", |ui| {
                    if fits.contains(&m.name) {
                        plain(ui, fits.join(", "));
                    } else {
                        ui.colored_label(
                            crate::nav_ui::TROUBLE,
                            format!("Too small for {}", m.name),
                        );
                    }
                });
            }
            None => value(ui, "Goes", |ui| {
                plain(ui, "Nowhere: its portal is gone or leads nowhere")
            }),
        }
        uuid(ui, &l.id);
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.add_space(8.0);
            ui.label(RichText::new("Nothing to keep up to date: move, resize or turn off a portal and its link follows.").color(DIM).font(small(ui)));
        });
        match buttons(ui, &["See other side", "Delete"], true) {
            Some(0) => {
                if let Some(ends) = m.ends(l) {
                    self.nav_other_side(&l.object, ends);
                }
            }
            Some(_) => {
                self.nav_delete();
            }
            None => {}
        }
    }

    /// What the object with this UUID is called.
    fn nav_object_name(&self, id: &str) -> Option<String> {
        if id.is_empty() {
            return None;
        }
        let w = &self.ed.world;
        let name = match w.lookup_id(id) {
            Some(ObjectRef::Brush(h)) => w
                .brushes
                .record(h)
                .map(|r| r.get("name").and_then(Value::as_str).unwrap_or("")),
            Some(ObjectRef::Thing(h)) => w.things.row(h).map(|r| &*w.things.names[r]),
            None => None,
        };
        Some(
            name.map_or("(gone)", |n| if n.is_empty() { "unnamed" } else { n })
                .to_string(),
        )
    }

    fn nav_path_rows(&mut self, ui: &mut Ui) {
        let Some(On::Path(kind, _)) = self.ui.nav.on.clone() else {
            return;
        };
        let patrol = kind == PathKind::Patrol;
        heading(
            ui,
            if patrol {
                "Selected patrol"
            } else {
                "Selected mover path"
            },
        );
        let Some(p) = self.ui.nav.path().cloned() else {
            let say = "Press in a view where its first stop goes.";
            value(ui, "Stops", |ui| plain(ui, say));
            return;
        };
        value(ui, if patrol { "Walked by" } else { "Taken by" }, |ui| {
            if p.users.is_empty() {
                dim(ui, if patrol { "Nobody" } else { "Nothing" });
            }
            for o in &p.users {
                let one = fio_editor::paths::Path {
                    users: vec![*o],
                    ..p.clone()
                };
                if ui
                    .link(self.path_name(&one))
                    .on_hover_text("Select it")
                    .clicked()
                {
                    self.nav_show_object(*o);
                }
            }
        });
        let length: f64 = p
            .legs()
            .map(|(a, b)| fio_nav::distance(p.stops[a].pos, p.stops[b].pos))
            .fold(0.0, |a, b| a + b);
        let round = if p.back_to.is_some() {
            ", round and round"
        } else {
            ""
        };
        value(ui, "Stops", |ui| {
            plain(ui, format!("{}{round}", p.stops.len()))
        });
        value(ui, "Length", |ui| plain(ui, format!("{length:.0} units")));
        for (i, s) in p.stops.iter().enumerate() {
            let (r, resp) = row(ui, false, Sense::click());
            sign(
                ui.painter(),
                pos2(r.min.x + 16.0, r.center().y),
                if patrol {
                    Shape::Diamond
                } else {
                    Shape::Square
                },
                path_colour(kind),
            );
            let (speed, wait) = self.stop_numbers(s.thing);
            let mut said = Vec::new();
            if wait > 0.0 {
                said.push(format!("waits {wait:.1} s"));
            }
            if speed != 1.0 {
                said.push(format!("speed {speed}\u{D7}"));
            }
            let said = said.join(", ");
            let f = small(ui);
            let w = qt::text_width(ui, &said, &f);
            ui.painter().text(
                pos2(r.max.x - 8.0, r.center().y),
                Align2::RIGHT_CENTER,
                said,
                f,
                DIM,
            );
            cut_text(
                ui,
                pos2(r.min.x + 32.0, r.center().y),
                r.width() - 48.0 - w,
                &format!("{}  {}", i + 1, s.name),
                qt::font(ui),
                qt::p().text,
            );
            if resp.clicked() {
                self.ui.nav.picked = vec![Pick::Dot(s.id.clone())];
                self.nav_frame(&[s.pos], 420.0);
            }
        }
        let takers = self.nav_takers(kind);
        let new: Vec<ObjectRef> = takers
            .into_iter()
            .filter(|o| !p.users.contains(o))
            .collect();
        let give = match (new.len(), patrol) {
            (0, _) => String::new(),
            (1, true) => "Give to the selected monster".into(),
            (n, true) => format!("Give to {n} selected monsters"),
            (_, false) => "Give to what is selected".into(),
        };
        let mut words = vec!["Turn round"];
        if !give.is_empty() {
            words.push(&give);
        }
        if patrol {
            words.push("Record anew");
        }
        match buttons(ui, &words, false).map(|b| words[b]) {
            Some("Turn round") => self.nav_reverse(),
            Some("Record anew") => self.nav_record(Record::Patrol),
            Some(_) => {
                self.path_edit(PathEdit::Give {
                    start: p.id().into(),
                    users: new,
                });
            }
            None => {}
        }
    }

    fn stop_numbers(&self, h: fio_world::Handle) -> (f64, f64) {
        let p = self
            .ed
            .world
            .things
            .row(h)
            .map(|r| &self.ed.world.things.props[r]);
        let n = |k: &str, or: f64| p.and_then(|p| p.get(k)?.as_f64()).unwrap_or(or);
        (n("speed", 1.0), n("wait_time", 0.0))
    }

    fn nav_show_object(&mut self, o: ObjectRef) {
        self.edit(fio_editor::Command::Select(vec![o]));
        (self.ui.nav.tab, self.ui.console_tab) = (false, false);
    }

    fn nav_stop_rows(&mut self, ui: &mut Ui, id: &str) {
        let Some(p) = self.ui.nav.path().cloned() else {
            return;
        };
        let Some(i) = p.stop(id) else { return };
        let s = &p.stops[i];
        heading(ui, "Selected stop");
        value(ui, "Name", |ui| plain(ui, &s.name));
        let of = if p.kind == PathKind::Patrol {
            "Patrol"
        } else {
            "Path of"
        };
        value(ui, of, |ui| plain(ui, self.path_name(&p)));
        let (mut speed, mut wait) = self.stop_numbers(s.thing);
        let was = (speed, wait);
        value(ui, "Waits", |ui| {
            ui.add(
                egui::DragValue::new(&mut wait)
                    .range(0.0..=9999.0)
                    .speed(0.1)
                    .max_decimals(1)
                    .suffix(" s"),
            );
        });
        value(ui, "Speed", |ui| {
            ui.add(
                egui::DragValue::new(&mut speed)
                    .range(0.01..=10.0)
                    .speed(0.01)
                    .max_decimals(2)
                    .suffix("\u{D7}"),
            );
            dim(ui, "on the way here");
        });
        let next = p
            .legs()
            .find(|l| l.0 == i)
            .map(|l| p.stops[l.1].name.clone());
        value(ui, "Leads to", |ui| {
            plain(
                ui,
                next.unwrap_or_else(|| "Nothing: the path ends here".into()),
            )
        });
        uuid(ui, id);
        for (key, now, then) in [("speed", speed, was.0), ("wait_time", wait, was.1)] {
            if now != then {
                let c = fio_editor::Command::SetThingProperty {
                    thing: s.thing,
                    key: key.into(),
                    value: Value::Float(now),
                };
                self.edit_now(c);
            }
        }
        match buttons(ui, &["Properties", "Delete"], true) {
            Some(0) => self.nav_show_stop(id),
            Some(_) => {
                self.nav_delete();
            }
            None => {}
        }
    }

    fn nav_leg_rows(&mut self, ui: &mut Ui, id: &str) {
        let Some(p) = self.ui.nav.path().cloned() else {
            return;
        };
        let Some((a, b)) = p.stop(id).and_then(|i| p.legs().find(|l| l.0 == i)) else {
            return;
        };
        heading(ui, "Selected leg");
        value(ui, "From", |ui| {
            plain(ui, &p.stops[a].name);
            dim(ui, "to");
            plain(ui, &p.stops[b].name);
        });
        value(ui, "Length", |ui| {
            plain(
                ui,
                format!(
                    "{:.0} units",
                    fio_nav::distance(p.stops[a].pos, p.stops[b].pos)
                ),
            )
        });
        match buttons(ui, &["Add stop in the middle", "End the path here"], true) {
            Some(0) => {
                if let Some(at) = self.nav_middle(&Pick::Line(id.into())) {
                    self.nav_split(id, at, 0);
                }
            }
            Some(_) => {
                self.path_edit(PathEdit::Lead {
                    from: id.into(),
                    to: None,
                });
            }
            None => {}
        }
    }
}

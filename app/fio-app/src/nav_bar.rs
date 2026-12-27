//! Navigation's bar over the 3D view: Record, the tools, the meshes and the
//! suggestions in turn; and the notes beside what they are about.

use egui::{pos2, vec2, Align2, Color32, FontId, Id, Painter, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};
use fio_editor::paths::PathKind;
use fio_nav::Tone;

use crate::nav_draw::{tip, tone, Space};
use crate::nav_ui::{rgb, Facing, GRAVITY, On, Record, Shape as Mark, Tool, OFFER, PORTAL};
use crate::{qt, App};

const GROUND: Color32 = Color32::from_rgb(0x1B, 0x21, 0x2B);
pub(crate) const EDGE: Color32 = Color32::from_rgb(0x3A, 0x44, 0x56);
pub(crate) const BUTTON: Color32 = Color32::from_rgb(0x2C, 0x34, 0x43);
const HOVER: Color32 = Color32::from_rgb(0x38, 0x42, 0x54);
pub(crate) const ON: Color32 = Color32::from_rgb(0xE8, 0x7A, 0x00);
pub(crate) const DIM: Color32 = Color32::from_rgb(0x8D, 0x95, 0xA3);
pub(crate) const RED: Color32 = Color32::from_rgb(0xC6, 0x28, 0x28);
pub(crate) const NOTE_GROUND: Color32 = Color32::from_rgba_premultiplied(0x13, 0x18, 0x21, 0xF2);

/// The bar's two rows.
const TOP: f32 = 38.0;
const UNDER: f32 = 34.0;
pub(crate) const HEIGHT: f32 = TOP + UNDER;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Icon {
    Record,
    Feet,
    Gravity,
    Select,
    Node,
    Link,
    Delete,
    Route,
    Close,
    Left,
    Right,
    Warn,
}

/// One of the bar's pictures, 18 points square about `c`.
pub(crate) fn icon(p: &Painter, c: Pos2, what: Icon, ink: Color32) {
    let at = |x: f32, y: f32| c + vec2(x - 9.0, y - 9.0);
    let pen = Stroke::new(1.8, ink);
    let line = |q: &[(f32, f32)]| p.add(Shape::line(q.iter().map(|q| at(q.0, q.1)).collect(), pen));
    match what {
        Icon::Record => {
            p.circle_filled(c, 6.0, Color32::from_rgb(0xFF, 0x3B, 0x30));
        }
        Icon::Feet => {
            // Two prints of shoes, one ahead of the other: sole and heel.
            let oval = |x: f32, y: f32, w: f32, h: f32, lean: f32| {
                let turn = egui::emath::Rot2::from_angle(lean);
                let round = (0..14).map(|i| Vec2::angled(i as f32 / 14.0 * std::f32::consts::TAU));
                p.add(Shape::convex_polygon(round.map(|v| at(x, y) + turn * vec2(v.x * w, v.y * h)).collect(), ink, Stroke::NONE));
            };
            for (x, y, lean) in [(5.0, 7.6, -0.14), (13.0, 4.6, 0.14)] {
                oval(x, y, 2.6, 4.0, lean);
                oval(x - lean * 6.5, y + 6.6, 1.9, 1.7, lean);
            }
        }
        Icon::Gravity => {
            // Something falling to a floor.
            line(&[(2.5, 15.5), (15.5, 15.5)]);
            line(&[(9.0, 2.0), (9.0, 11.5)]);
            line(&[(5.0, 8.0), (9.0, 12.0), (13.0, 8.0)]);
        }
        Icon::Select => {
            // (Two convex parts: the head and the tail.)
            p.add(Shape::convex_polygon(vec![at(4.0, 2.0), at(14.0, 9.0), at(9.0, 10.0), at(4.0, 14.0)], ink, Stroke::NONE));
            p.add(Shape::convex_polygon(vec![at(7.4, 10.4), at(9.6, 9.6), at(12.2, 15.0), at(10.2, 16.0)], ink, Stroke::NONE));
        }
        Icon::Node => {
            p.circle_filled(c, 3.5, ink);
            for q in [[(9.0, 1.0), (9.0, 4.0)], [(9.0, 14.0), (9.0, 17.0)], [(1.0, 9.0), (4.0, 9.0)], [(14.0, 9.0), (17.0, 9.0)]] {
                line(&q);
            }
        }
        Icon::Link => {
            p.circle_filled(at(3.5, 14.0), 2.6, ink);
            p.circle_filled(at(14.5, 4.0), 2.6, ink);
            line(&[(5.0, 12.5), (13.0, 5.5)]);
        }
        Icon::Delete => {
            line(&[(3.0, 5.0), (15.0, 5.0)]);
            line(&[(7.0, 5.0), (7.0, 3.0), (11.0, 3.0), (11.0, 5.0)]);
            line(&[(5.0, 5.0), (6.0, 15.0), (12.0, 15.0), (13.0, 5.0)]);
        }
        Icon::Route => {
            line(&[(3.0, 15.0), (3.6, 12.0), (5.6, 10.7), (8.5, 10.6), (11.4, 10.4), (13.4, 9.0), (14.0, 6.0)]);
            line(&[(11.0, 6.0), (14.0, 3.0), (17.0, 6.0)]);
        }
        Icon::Close => {
            line(&[(4.0, 4.0), (14.0, 14.0)]);
            line(&[(14.0, 4.0), (4.0, 14.0)]);
        }
        Icon::Left => {
            p.add(Shape::convex_polygon(vec![at(5.5, 9.0), at(12.0, 4.5), at(12.0, 13.5)], ink, Stroke::NONE));
        }
        Icon::Right => {
            p.add(Shape::convex_polygon(vec![at(12.5, 9.0), at(6.0, 4.5), at(6.0, 13.5)], ink, Stroke::NONE));
        }
        Icon::Warn => {
            let pen = Stroke::new(1.5, ink);
            p.add(Shape::closed_line(vec![at(9.0, 3.0), at(15.5, 14.5), at(2.5, 14.5)], pen));
            p.line_segment([at(9.0, 7.0), at(9.0, 10.8)], pen);
            p.circle_filled(at(9.0, 12.7), 0.9, ink);
        }
    }
}

/// A button of the bar, a note or the tab's rows.
pub(crate) struct Button<'a> {
    pub icon: Option<Icon>,
    /// A square of colour before the words.
    pub swatch: Option<Color32>,
    /// The swatch's sign: a mesh's, a patrol's, a mover path's.
    pub shape: Mark,
    pub text: &'a str,
    /// Dimmer, after the words: the key it is.
    pub key: &'a str,
    pub fill: Color32,
    pub ink: Color32,
    pub high: f32,
    /// Leads on: a small triangle after the words.
    pub on: bool,
}

impl Default for Button<'_> {
    fn default() -> Self {
        Button { icon: None, swatch: None, shape: Mark::Round, text: "", key: "", fill: BUTTON, ink: qt::p().text, high: 28.0, on: false }
    }
}

impl Button<'_> {
    pub fn font(&self, ui: &Ui) -> FontId {
        let f = qt::font(ui);
        if self.high < 25.0 {
            return FontId::new(f.size - 1.0, f.family);
        }
        f
    }

    pub fn wide(&self, ui: &Ui) -> f32 {
        let f = self.font(ui);
        let words = if self.text.is_empty() { 0.0 } else { qt::text_width(ui, self.text, &f) };
        let key = if self.key.is_empty() { 0.0 } else { 6.0 + qt::text_width(ui, self.key, &f) };
        let sign = if self.icon.is_some() { 18.0 } else { 0.0 } + if self.swatch.is_some() { 16.0 } else { 0.0 };
        let gap = if sign > 0.0 && words > 0.0 { 6.0 } else { 0.0 };
        let pad = if words == 0.0 { 7.0 } else { 8.0 };
        sign + gap + words + key + pad * 2.0 + if self.on { 10.0 } else { 0.0 }
    }

    pub fn show(&self, ui: &Ui, r: Rect, id: Id) -> egui::Response {
        let resp = ui.interact(r, id, Sense::click());
        let p = ui.painter();
        let fill = match (resp.hovered(), self.fill) {
            (true, BUTTON) => HOVER,
            (true, c) => c.gamma_multiply(1.12),
            (false, c) => c,
        };
        p.rect_filled(r, 2.0, fill);
        let f = self.font(ui);
        let mut x = r.min.x + if self.text.is_empty() { 7.0 } else { 8.0 };
        if let Some(i) = self.icon {
            icon(p, pos2(x + 9.0, r.center().y), i, self.ink);
            x += 24.0;
        }
        if let Some(c) = self.swatch {
            crate::nav_panel::sign(p, pos2(x + 8.0, r.center().y), self.shape, c);
            x += 22.0;
        }
        x = p.text(pos2(x, r.center().y), Align2::LEFT_CENTER, self.text, f.clone(), self.ink).right();
        if self.on {
            let c = pos2(x + 5.0, r.center().y + 1.0);
            p.add(egui::Shape::convex_polygon(vec![c + vec2(0.0, -4.0), c + vec2(6.0, 0.0), c + vec2(0.0, 4.0)], self.ink, Stroke::NONE));
        }
        if !self.key.is_empty() {
            p.text(pos2(x + 6.0, r.center().y), Align2::LEFT_CENTER, self.key, f, DIM);
        }
        resp
    }
}

fn nid(what: impl std::hash::Hash + std::fmt::Debug) -> Id {
    Id::NULL.with(("nav-bar", what))
}

/// Lays buttons along a row from the left.
pub(crate) struct Along {
    pub x: f32,
    pub y: f32,
}

impl Along {
    pub fn put(&mut self, ui: &Ui, b: Button, id: Id) -> egui::Response {
        let r = Rect::from_min_size(pos2(self.x, self.y - b.high * 0.5), vec2(b.wide(ui), b.high));
        self.x = r.max.x + 6.0;
        b.show(ui, r, id)
    }

    pub fn line(&mut self, ui: &Ui) {
        ui.painter().vline(self.x, self.y - 11.0..=self.y + 11.0, Stroke::new(1.0, EDGE));
        self.x += 7.0;
    }
}

impl App {
    /// The bar along the top of the 3D view.
    pub(crate) fn nav_bar(&mut self, ui: &mut Ui, r: Rect) {
        ui.interact(r, nid("ground"), Sense::click_and_drag());
        self.ui.nav.covered = vec![r];
        let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt("nav-bar"));
        ui.set_clip_rect(ui.clip_rect().intersect(r));
        let ui = &mut ui;
        let p = ui.painter().clone();
        p.rect_filled(r, 0.0, GROUND);
        p.hline(r.x_range(), r.min.y + TOP - 0.5, Stroke::new(1.0, EDGE));
        p.hline(r.x_range(), r.max.y - 0.5, Stroke::new(1.0, EDGE));
        self.nav_bar_tools(ui, Rect::from_min_size(r.min, vec2(r.width(), TOP)));
        self.nav_bar_nets(ui, Rect::from_min_max(pos2(r.min.x, r.min.y + TOP), r.max));
    }

    fn nav_bar_tools(&mut self, ui: &mut Ui, r: Rect) {
        let close = Button { icon: Some(Icon::Close), ..Default::default() };
        let cr = Rect::from_min_size(pos2(r.max.x - 40.0, r.center().y - 14.0), vec2(32.0, 28.0));
        let path = matches!(self.ui.nav.on, Some(On::Path(..)));
        let tool = self.ui.nav.tool;
        let node = if path { "Add stop" } else { "Add node" };
        let rows = [
            (Icon::Select, "Select", Some(Tool::Select), "Choose nodes and links, and drag them\nDrag over several, or Shift-click, to choose them together"),
            (Icon::Node, node, Some(Tool::AddNode), "Press on the floor to add one there; on a link, it goes into the link"),
            (Icon::Link, "Add link", Some(Tool::AddLink), "Drag from one node to another, onto a portal, or to empty floor for a new node there"),
            (Icon::Delete, "Delete", None, "Delete the nodes and links chosen (Del)"),
            (Icon::Route, "Test route", Some(Tool::TestRoute), "Press on two places to see the way a monster of this mesh takes between them"),
        ];
        // Without room for the words, the pictures alone.
        let button = |words: bool, i: Icon, text: &'static str, on: bool| Button {
            icon: Some(i),
            text: if words { text } else { "" },
            fill: if on { ON } else { BUTTON },
            ink: Color32::WHITE,
            ..Default::default()
        };
        let busy = self.ui.nav.scout.is_some() || self.ui.nav.watch.on();
        let scouts = if busy { "Stop scout" } else { "Scout" };
        let all = |words: bool| {
            let tools: f32 = rows.iter().map(|t| button(words, t.0, t.1, false).wide(ui) + 6.0).sum();
            let first = button(words, Icon::Record, "Record", false).wide(ui) + button(words, Icon::Feet, scouts, false).wide(ui);
            first + 27.0 + tools
        };
        let words = r.min.x + all(true) < cr.min.x;
        let mut row = Along { x: r.min.x + 8.0, y: r.center().y };
        let record = row.put(ui, Button { ink: qt::p().text, ..button(words, Icon::Record, "Record", false) }, nid("record"));
        #[cfg(test)]
        self.ui.nav.places.insert("record".into(), record.rect);
        if record.on_hover_text("Play the map and leave nodes behind as you walk").clicked() {
            let what = match &self.ui.nav.on {
                Some(On::Path(PathKind::Patrol, _)) => Record::Patrol,
                Some(On::Mesh(id)) => Record::Mesh(id.clone()),
                _ => Record::Mesh(self.nav_doc().meshes.first().map_or(String::new(), |m| m.id.clone())),
            };
            self.nav_record(what);
        }
        let resp = row.put(ui, Button { ink: qt::p().text, ..button(words, Icon::Feet, scouts, busy) }, nid("scout"));
        self.nav_scout_button(resp);
        row.line(ui);
        for (i, text, sets, say) in rows {
            let resp = row.put(ui, button(words, i, text, sets == Some(tool)), nid(text));
            #[cfg(test)]
            self.ui.nav.places.insert(text.into(), resp.rect);
            if !resp.on_hover_text(say).clicked() {
                continue;
            }
            match sets {
                Some(t) => {
                    if t == Tool::TestRoute && path {
                        self.ui.status = "Test route: choose the mesh to test first".into();
                        continue;
                    }
                    let nav = &mut self.ui.nav;
                    nav.tool = t;
                    (nav.join, nav.route, nav.ask_delete) = (None, None, false);
                    nav.ends.clear();
                }
                None => {
                    if !self.nav_delete() {
                        self.ui.nav.ask_delete = true;
                        self.ui.nav.quiet = true;
                    }
                }
            }
        }
        if close.show(ui, cr, nid("close")).on_hover_text("Close Navigation").clicked() {
            self.open_navigation(false);
        }
    }

    fn nav_bar_nets(&mut self, ui: &mut Ui, r: Rect) {
        let doc = self.nav_doc();
        let y = r.center().y - 0.5;
        // Right to left: the suggestions in turn.
        let n = self.ui.nav.advice.len();
        let arrow = |i| Button { icon: Some(i), high: 26.0, ..Default::default() };
        let mut x = r.max.x - 8.0 - 32.0;
        let next = arrow(Icon::Right).show(ui, Rect::from_min_size(pos2(x, y - 13.0), vec2(32.0, 26.0)), nid("next"));
        #[cfg(test)]
        self.ui.nav.places.insert("next".into(), next.rect);
        let words = if n == 0 { "0".to_string() } else { format!("{} / {n}", self.ui.nav.at + 1) };
        let ink = if n == 0 { DIM } else { OFFER };
        let f = qt::font(ui);
        x -= 6.0;
        x = ui.painter().text(pos2(x, y), Align2::RIGHT_CENTER, words, f, ink).left() - 21.0;
        icon(ui.painter(), pos2(x + 9.0, y), Icon::Warn, ink);
        x -= 38.0;
        let before = arrow(Icon::Left).show(ui, Rect::from_min_size(pos2(x, y - 13.0), vec2(32.0, 26.0)), nid("before"));
        if next.on_hover_text("The next suggestion").clicked() {
            self.nav_step(1);
        }
        if before.on_hover_text("The suggestion before").clicked() {
            self.nav_step(-1);
        }
        // Left to right: the meshes, and the path being edited.
        let mut tabs: Vec<(On, String, Color32)> = doc.meshes.iter().map(|m| (On::Mesh(m.id.clone()), m.name.clone(), rgb(m.colour))).collect();
        let on = self.ui.nav.on.clone();
        if let Some(On::Path(k, id)) = &on {
            let name = self.ui.nav.path().map(|p| self.path_name(p)).filter(|_| !id.is_empty());
            let name = name.unwrap_or_else(|| if *k == PathKind::Patrol { "New patrol" } else { "New mover path" }.into());
            tabs.push((On::Path(*k, id.clone()), name, crate::nav_ui::path_colour(*k)));
        }
        let tab = |c: Color32, on: bool| Button { swatch: Some(c), ink: if on { qt::p().text } else { DIM }, high: 26.0, ..Default::default() };
        let room = x - 8.0;
        let wide = |words: bool| tabs.iter().map(|t| Button { text: if words { &t.1 } else { "" }, ..tab(t.2, false) }.wide(ui) + 6.0).sum::<f32>();
        let words = r.min.x + 8.0 + wide(true) + 30.0 < room;
        let mut row = Along { x: r.min.x + 8.0, y };
        for (o, name, c) in &tabs {
            let mine = on.as_ref() == Some(o);
            let shape = match o {
                On::Mesh(_) => Mark::Round,
                On::Path(PathKind::Patrol, _) => Mark::Diamond,
                On::Path(..) => Mark::Square,
            };
            let b = Button { text: if words || mine { name } else { "" }, shape, ..tab(*c, mine) };
            if row.x + b.wide(ui) > room - 30.0 {
                break;
            }
            let at = Rect::from_min_size(pos2(row.x, y - 13.0), vec2(b.wide(ui), 26.0));
            let resp = row.put(ui, b, nid(("net", o)));
            if mine {
                ui.painter().rect_filled(Rect::from_min_max(pos2(at.min.x, at.max.y - 3.0), at.max), 0.0, *c);
            }
            if resp.on_hover_text(name).clicked() {
                self.nav_edit_on(o.clone());
            }
        }
        let plus = row.put(ui, Button { text: "+", ink: DIM, high: 26.0, ..Default::default() }, nid("new"));
        egui::Popup::menu(&plus).show(|ui| {
            qt::menu(ui);
            if ui.button("New mesh").clicked() {
                self.nav_new_mesh();
            }
            if ui.button("New patrol").on_hover_text("Stops for monsters to walk: what is selected in the map takes it").clicked() {
                self.nav_new_path(PathKind::Patrol);
            }
            if ui.button("New mover path").on_hover_text("Stops for a mover, light or camera: what is selected in the map takes it").clicked() {
                self.nav_new_path(PathKind::Mover);
            }
            qt::menu_strip(ui, qt::MENU_STRIP);
        });
        if self.ui.nav.volumes {
            self.nav_gravity_button(ui, &mut row, room);
        }
    }

    /// How the views show the gravity volumes: as the map starts, or once a
    /// wire has turned them.
    fn nav_gravity_button(&mut self, ui: &mut Ui, row: &mut Along, room: f32) {
        let scene = self.nav_scene();
        let turned = self.ui.nav.gravity.clone();
        let facing = self.ui.nav.facing;
        let text = match facing {
            Facing::All => "Gravity: all".to_string(),
            Facing::One(up) => format!("Gravity: {}", crate::nav_edit::pull_word(up)),
        };
        // (Those there are nodes for, and down.)
        let mut ups: Vec<u8> = self.nav_doc().meshes.iter().flat_map(|m| m.nodes.iter().map(|n| n.up)).collect();
        ups.extend(scene.turnings().iter().flat_map(|t| t.ups.iter().copied()));
        ups.push(0);
        ups.sort_unstable();
        ups.dedup();
        let b = Button { icon: Some(Icon::Gravity), text: &text, ink: GRAVITY, high: 26.0, on: true, ..Default::default() };
        let b = if row.x + b.wide(ui) > room { Button { text: "", on: false, ..b } } else { b };
        let resp = row.put(ui, b, nid("gravity"));
        #[cfg(test)]
        self.ui.nav.places.insert("gravity".into(), resp.rect);
        let (mut pick, mut face) = (None, None);
        egui::Popup::menu(&resp).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            qt::menu(ui);
            ui.set_width(230.0);
            ui.label("Nodes in front");
            let all = ups.iter().map(|up| (Facing::One(*up), crate::nav_edit::pull_word(*up)));
            for (f, word) in all.chain([(Facing::All, "All".to_string())]) {
                let resp = ui.selectable_label(facing == f, &word).on_hover_text("The nodes for the other ways are faint");
                #[cfg(test)]
                self.ui.nav.places.insert(format!("facing {word}"), resp.rect);
                if resp.clicked() {
                    face = Some(f);
                }
            }
            ui.separator();
            for t in scene.turnings() {
                let now = turned.iter().find(|g| g.0 == t.id).map_or(t.up(), |g| g.1);
                ui.label(egui::RichText::new(&t.name).color(GRAVITY));
                for &up in &t.ups {
                    let word = crate::nav_edit::pull_word(up);
                    let say = match (up == t.up(), t.ups.len()) {
                        (_, 1) => format!("{word}, always"),
                        (true, _) => format!("{word}, as the map starts"),
                        _ => format!("{word}, once a wire turns it"),
                    };
                    let resp = ui.selectable_label(now == up, say);
                    #[cfg(test)]
                    self.ui.nav.places.insert(format!("gravity {word}"), resp.rect);
                    if resp.clicked() {
                        pick = Some((t.id.clone(), up));
                    }
                }
            }
            qt::menu_strip(ui, qt::MENU_STRIP);
        });
        if let Some(f) = face {
            self.ui.nav.facing = f;
        }
        resp.on_hover_text("One gravity at a time: the nodes for the others are faint. A volume that can turn is shown turned: nodes that hold nobody then are drawn dashed, and Test route goes by it\nFor example: choose Up for a hall that a button turns over, and add the nodes on its ceiling");
        if let Some((volume, up)) = pick {
            self.nav_gravity(&volume, up);
        }
    }

    /// The notes in the 3D view: the suggestion pointed at, the tool's tip,
    /// and whether to join what a deleted node leaves.
    pub(crate) fn nav_notes(&mut self, ui: &mut Ui, space: Space) {
        let view = space.rect();
        let clear = Rect::from_min_max(pos2(view.min.x, view.min.y + HEIGHT), view.max).shrink(10.0);
        if let Some(j) = self.ui.nav.join.clone() {
            let at = space.at(j.at).filter(|p| clear.contains(*p));
            let said = self.note(ui, clear, at, None, OFFER, "", "Join its neighbours?", "The node is gone: link the two it stood between?", &["Join", "No"]);
            match said {
                Some(0) => self.nav_join(),
                Some(_) => self.ui.nav.join = None,
                None => {}
            }
            return;
        }
        let path = matches!(self.ui.nav.on, Some(On::Path(..)));
        let nav = &self.ui.nav;
        let tool = match nav.route {
            _ if nav.ask_delete && nav.picked.is_empty() => Some(("Delete:", "choose nodes or links first: click one, or drag a box round several.")),
            Some(None) => Some(("Test route:", "there is no way between them. Press again to try another.")),
            // (Select's makes way for a suggestion's note, and for what is chosen.)
            _ if nav.tool == Tool::Select && (!nav.picked.is_empty() || self.nav_told().is_some()) => None,
            _ if nav.watch.on() => Some(("Scout:", "this is the way it went. Its nodes and links are there already: edit them, or press Esc to stop watching.")),
            _ if nav.scout.is_some() => Some(("Scout:", "it goes wherever its body fits. Stop scout keeps what it has found.")),
            _ => tip(nav.tool, path, nav.ends.len(), nav.volumes),
        };
        if let Some((lead, say)) = tool {
            self.nav_tip(ui, clear, lead, say);
        }
        let Some(s) = self.nav_told().cloned() else { return };
        let n = self.ui.nav.advice.len();
        let i = self.ui.nav.at;
        let c = tone(s.tone);
        let at = space.at(s.at).filter(|p| clear.expand(6.0).contains(*p));
        // The top of the door or portal it is about: the note is over it.
        let high = (self.ui.nav.scene_now()).and_then(|m| m.solid(&s.object).map(|d| d.hi[1])).or(s.gap.map(|g| g.1[1]));
        let top = high.filter(|_| space.is_3d()).and_then(|y| space.at([s.at[0], y, s.at[2]]));
        let mut buttons = Vec::new();
        if !s.button.is_empty() {
            buttons.push(s.button);
        }
        let portal = s.tone == Tone::Portal;
        buttons.extend(["Ignore", if portal { "See other side" } else { "Next" }]);
        let count = format!("{} of {n}", i + 1);
        let c = if s.tone == Tone::Note { OFFER } else { c };
        match self.note(ui, clear, at, top, if portal { PORTAL } else { c }, &count, &s.short, &s.detail, &buttons).map(|b| buttons[b]) {
            Some("Ignore") => self.nav_ignore(i),
            Some("Next") => self.nav_step(1),
            Some("See other side") => {
                if let Some(ends) = s.line {
                    self.nav_other_side(&s.object, ends);
                }
            }
            Some(_) => self.nav_take(i),
            None => {}
        }
    }

    fn nav_tip(&mut self, ui: &Ui, clear: Rect, lead: &str, say: &str) {
        let p = ui.painter();
        let f = FontId::new(qt::font(ui).size - 1.0, qt::font(ui).family);
        let b = FontId::new(f.size, qt::bold(ui).family);
        let lead = p.layout_no_wrap(lead.into(), b, Color32::from_rgb(0xF0, 0x80, 0x00));
        let room = (clear.width() - lead.size().x - 30.0).max(120.0);
        let say = p.layout(say.into(), f, qt::p().text, room);
        let size = vec2(lead.size().x + say.size().x + 25.0, say.size().y + 11.0);
        let r = Rect::from_min_size(pos2(clear.min.x, clear.max.y - size.y), size);
        p.rect(r, 4.0, NOTE_GROUND, Stroke::new(1.0, EDGE), egui::StrokeKind::Inside);
        let x = r.min.x + 9.0;
        p.galley(pos2(x, r.min.y + 5.0), lead.clone(), Color32::WHITE);
        p.galley(pos2(x + lead.size().x + 7.0, r.min.y + 5.0), say, Color32::WHITE);
    }

    /// A note beside `at` with its buttons, the first in orange: the one
    /// clicked.
    #[allow(clippy::too_many_arguments)]
    fn note(&mut self, ui: &Ui, clear: Rect, at: Option<Pos2>, top: Option<Pos2>, c: Color32, count: &str, short: &str, detail: &str, buttons: &[&str]) -> Option<usize> {
        let p = ui.painter();
        let size = qt::font(ui).size;
        let f = |by: f32| FontId::new(size + by, qt::font(ui).family);
        fn button(i: usize, t: &str) -> Button<'_> {
            Button {
                text: t,
                on: t == "Next",
                high: 24.0,
                fill: if i == 0 && t != "Ignore" { ON } else { BUTTON },
                ink: if i == 0 { Color32::WHITE } else { qt::p().text },
                ..Default::default()
            }
        }
        let row: f32 = buttons.iter().enumerate().map(|(i, t)| button(i, t).wide(ui) + 5.0).sum::<f32>() - 5.0;
        let wide = 242.0f32.max(row);
        let mut job = egui::text::LayoutJob::default();
        let put = |job: &mut egui::text::LayoutJob, t: &str, f: FontId, c| job.append(t, 0.0, egui::TextFormat { font_id: f, color: c, ..Default::default() });
        if !count.is_empty() {
            put(&mut job, count, f(0.0), c);
            put(&mut job, "  ", f(0.0), c);
        }
        put(&mut job, short, f(0.0), qt::p().text);
        job.wrap.max_width = wide;
        let head = p.layout_job(job);
        let rest = p.layout(detail.into(), f(-1.0), DIM, wide);
        let size = vec2(wide + 20.0, 8.0 + head.size().y + 3.0 + rest.size().y + 7.0 + 24.0 + 9.0);
        // Above it and to the left, else below; never over it, nor off the view.
        let r = match at {
            Some(q) => {
                let over = top.map_or(f32::MIN, |t| t.y - size.y - 24.0);
                let y = if over > clear.min.y { over } else if q.y - size.y - 60.0 > clear.min.y { q.y - size.y - 60.0 } else { q.y + 46.0 };
                Rect::from_min_size(pos2(q.x - size.x * 0.5 - 20.0, y), size)
            }
            None => Rect::from_min_size(clear.min, size),
        };
        let r = r.translate(vec2(
            (clear.min.x - r.min.x).max(0.0) + (clear.max.x - r.max.x).min(0.0),
            (clear.min.y - r.min.y).max(0.0) + (clear.max.y - r.max.y).min(0.0),
        ));
        ui.interact(r, nid("note"), Sense::click_and_drag());
        self.ui.nav.covered.push(r);
        if let Some(q) = at.filter(|q| !r.contains(*q)) {
            let from = pos2(q.x.clamp(r.min.x + 12.0, r.max.x - 12.0), if q.y > r.max.y { r.max.y } else { r.min.y });
            let to = top.filter(|t| t.y > r.max.y).unwrap_or(from + (q - from) * 0.75);
            p.line_segment([from, to], Stroke::new(2.0, c));
        }
        p.rect(r, 4.0, NOTE_GROUND, Stroke::new(1.5, c), egui::StrokeKind::Inside);
        let mut y = r.min.y + 8.0;
        p.galley(pos2(r.min.x + 10.0, y), head.clone(), Color32::WHITE);
        y += head.size().y + 3.0;
        p.galley(pos2(r.min.x + 10.0, y), rest.clone(), Color32::WHITE);
        y += rest.size().y + 7.0 + 12.0;
        let mut row = Along { x: r.min.x + 10.0, y };
        let mut hit = None;
        for (i, t) in buttons.iter().enumerate() {
            let resp = row.put(ui, button(i, t), nid(("note", *t)));
            row.x -= 1.0;
            #[cfg(test)]
            self.ui.nav.places.insert(format!("note {t}"), resp.rect);
            if resp.clicked() {
                hit = Some(i);
            }
        }
        hit
    }
}

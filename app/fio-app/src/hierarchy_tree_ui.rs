//! The Scene Hierarchy's tree, drawn (`fio_app::hierarchy_tree`): one line a
//! row, only the rows in view laid out.

use std::collections::HashSet;

use super::{hierarchy_ui, App};
use crate::nav_ui::{count, On};
use crate::qt;
use egui::{pos2, vec2, Align2, Color32, FontId, Key, Rect, Sense, Stroke, Ui};
use fio_app::hierarchy::{self, Changed, Objects, Sort};
use fio_app::hierarchy_menu::{TAG_KEY, THING_TAG_KEY};
use fio_app::hierarchy_tree::{self as tree, Besides, Item, NavMesh, Node, Open};
use fio_editor::{Command, Editor};
use fio_json::Value;
use fio_world::journal::{Cursor, Drained, STATE};
use fio_world::{ObjectRef, World};

const INDENT: f32 = 12.0;
const HIDDEN: Color32 = Color32::from_rgb(0xFF, 0xAC, 0x1C);
const LINE: Color32 = Color32::from_rgb(0x3a, 0x44, 0x56);

/// Names written into the tree as it stands; more, and it is built again.
const FEW: usize = 8;

/// The tree and what is open in it. What it shows of an object is read again
/// when the journals name it (STATE); the tree is built again when that is
/// another now, but for a name alone, or when what is asked of it changes.
/// Movement and idle frames cost nothing.
#[derive(Default)]
pub(crate) struct Outline {
    cursors: Option<(Cursor, Cursor)>,
    objects: Objects,
    nodes: Vec<Node>,
    /// The node of each object: of the brushes, and of the things, by slot.
    at: [Vec<u32>; 2],
    rows: Vec<u32>,
    open: Open,
    pub sort: Sort,
    whole_word: bool,
    /// What the tree was last built from.
    built: Option<(String, Sort, bool, Besides)>,
    /// The navigation mesh chosen here, while no object is.
    pub mesh: Option<String>,
    /// The selection last seen: a new one made elsewhere is scrolled to.
    seen: Vec<ObjectRef>,
    chosen: HashSet<ObjectRef>,
    /// The nodes of the chosen, ascending: looked for once a tree and a
    /// selection.
    chosen_at: Option<Vec<u32>>,
    /// Where a Shift+click's range starts.
    anchor: Option<ObjectRef>,
    pub rebuilt: usize,
}

impl Outline {
    fn refresh(&mut self, w: &mut World, search: &str, mut besides: Besides, playing: bool) {
        // Play's writes rename nothing; its end is seen here as one change.
        if playing && self.built.is_some() {
            return;
        }
        let drained = self
            .cursors
            .map(|(t, b)| (w.drain_things(t), w.drain_brushes(b)));
        let mut changed = match drained {
            Some((Drained::Rows(t), Drained::Rows(b))) => self.objects.follow(w, &b, &t),
            _ => {
                if drained.is_none() {
                    self.cursors = Some((w.subscribe_things(STATE), w.subscribe_brushes(STATE)));
                }
                self.objects = Objects::read(w);
                Changed::More
            }
        };
        let search = search.trim().to_string();
        if !search.is_empty() {
            let named = |m: &NavMesh| hierarchy::matches(&m.name, &search, self.whole_word);
            besides.meshes.retain(named);
        }
        let asked = (search, self.sort, self.whole_word, besides);
        if self.built.as_ref() != Some(&asked) {
            changed = Changed::More;
        }
        match changed {
            Changed::Nothing => return,
            // In the order they were made, a name moves nothing.
            Changed::Names(of)
                if of.len() <= FEW && asked.0.is_empty() && asked.1 == Sort::Default =>
            {
                for o in of {
                    if let Some((at, label)) = self.node_of(o).zip(hierarchy::label(w, o)) {
                        self.nodes[at].label = label;
                    }
                }
                return;
            }
            _ => {}
        }
        let found: Option<HashSet<ObjectRef>> = (!asked.0.is_empty()).then(|| {
            self.objects
                .find(w, &asked.0, asked.2)
                .into_iter()
                .collect()
        });
        self.nodes = tree::build(&self.objects, w, self.sort, &asked.3, found.as_ref());
        self.at.iter_mut().for_each(Vec::clear);
        for (i, n) in self.nodes.iter().enumerate() {
            let Item::Object(o) = n.item else { continue };
            let (table, slot) = slot_of(o);
            let of = &mut self.at[table];
            if of.len() <= slot {
                of.resize(slot + 1, u32::MAX);
            }
            of[slot] = i as u32;
        }
        self.built = Some(asked);
        self.chosen_at = None;
        self.rebuilt += 1;
        self.show_rows();
    }

    /// `objects` are the chosen ones.
    fn choose(&mut self, objects: &[ObjectRef]) {
        self.chosen = objects.iter().copied().collect();
        self.chosen_at = None;
    }

    /// The node of `o`, if the tree shows it.
    fn node_of(&self, o: ObjectRef) -> Option<usize> {
        let (table, slot) = slot_of(o);
        let i = *self.at[table].get(slot)? as usize;
        (self.nodes.get(i)?.item == Item::Object(o)).then_some(i)
    }

    fn find_chosen(&mut self) {
        if self.chosen_at.is_none() {
            let at = self.chosen.iter().filter_map(|&o| self.node_of(o));
            let mut at: Vec<u32> = at.map(|i| i as u32).collect();
            at.sort_unstable();
            self.chosen_at = Some(at);
        }
    }

    /// Whether a chosen object stands under row `i`, which ends at `end`.
    fn holds_chosen(&self, i: usize, end: u32) -> bool {
        let at = self.chosen_at.as_deref().unwrap_or_default();
        at.get(at.partition_point(|&c| c <= i as u32))
            .is_some_and(|&c| c < end)
    }

    fn searching(&self) -> bool {
        self.built.as_ref().is_some_and(|b| !b.0.is_empty())
    }

    fn show_rows(&mut self) {
        self.rows = tree::visible(&self.nodes, &self.open, self.searching());
    }

    /// The objects at and under row `i`.
    fn under(&self, i: usize) -> Vec<ObjectRef> {
        self.nodes[i..self.nodes[i].end as usize]
            .iter()
            .filter_map(|n| {
                if let Item::Object(o) = n.item {
                    Some(o)
                } else {
                    None
                }
            })
            .collect()
    }

    /// The rows from the anchor to `to`, as they are drawn.
    fn range_to(&self, to: ObjectRef) -> Vec<ObjectRef> {
        let drawn = || {
            self.rows
                .iter()
                .filter_map(|&i| match self.nodes[i as usize].item {
                    Item::Object(o) => Some(o),
                    _ => None,
                })
        };
        let at = |o: ObjectRef| drawn().position(|d| d == o);
        match (self.anchor.and_then(at), at(to)) {
            (Some(a), Some(b)) => drawn().skip(a.min(b)).take(a.abs_diff(b) + 1).collect(),
            _ => vec![to],
        }
    }
}

/// Which table of an object's, and its place there.
fn slot_of(o: ObjectRef) -> (usize, usize) {
    match o {
        ObjectRef::Brush(h) => (0, h.slot as usize),
        ObjectRef::Thing(h) => (1, h.slot as usize),
    }
}

/// Hidden, locked, and its tag's colour.
fn status(ed: &Editor, o: ObjectRef) -> (bool, bool, Option<Color32>) {
    let w = &ed.world;
    let (record, key) = match o {
        ObjectRef::Brush(h) => (w.brushes.row(h).map(|r| &w.brushes.records[r]), TAG_KEY),
        ObjectRef::Thing(h) => (w.things.row(h).map(|r| &w.things.props[r]), THING_TAG_KEY),
    };
    let on = |k: &str| record.and_then(|r| r.get(k)).is_some_and(Value::truthy);
    let tag = record
        .and_then(|r| fio_app::scene::tag_of(r, key))
        .map(|[r, g, b]| Color32::from_rgb(r, g, b));
    (on("hidden"), on("lock"), tag)
}

/// A crossed-out eye, 12 wide.
fn eye(p: &egui::Painter, c: egui::Pos2) {
    let line = Stroke::new(1.2, HIDDEN);
    let half = |s: f32| {
        [
            (-6.0, 0.0),
            (-3.0, -3.5),
            (0.0, -4.5),
            (3.0, -3.5),
            (6.0, 0.0),
        ]
        .map(|(x, y)| c + vec2(x, y * s))
        .to_vec()
    };
    p.line(half(1.0), line);
    p.line(half(-1.0), line);
    p.circle_filled(c, 1.6, HIDDEN);
    p.line_segment([c + vec2(-5.0, 5.0), c + vec2(5.0, -5.0)], line);
}

/// A padlock, 9 wide.
fn padlock(p: &egui::Painter, c: egui::Pos2) {
    let colour = Color32::from_rgb(190, 198, 210);
    let shackle = [
        (-2.8, 0.0),
        (-2.8, -2.6),
        (-1.4, -4.6),
        (1.4, -4.6),
        (2.8, -2.6),
        (2.8, 0.0),
    ];
    p.line(
        shackle.map(|(x, y)| c + vec2(x, y)).to_vec(),
        Stroke::new(1.3, colour),
    );
    p.rect_filled(
        Rect::from_center_size(c + vec2(0.0, 2.6), vec2(9.0, 6.0)),
        1.0,
        colour,
    );
}

/// The triangle that opens and closes a row.
fn triangle(p: &egui::Painter, c: egui::Pos2, open: bool, colour: Color32) {
    let pts = if open {
        vec![
            c + vec2(-4.0, -2.0),
            c + vec2(4.0, -2.0),
            c + vec2(0.0, 3.0),
        ]
    } else {
        vec![
            c + vec2(-2.0, -4.0),
            c + vec2(3.0, 0.0),
            c + vec2(-2.0, 4.0),
        ]
    };
    p.add(egui::Shape::convex_polygon(pts, colour, Stroke::NONE));
}

impl App {
    pub(crate) fn outliner(&mut self, ui: &mut Ui) {
        let q = qt::p();
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        let playing = self.playing();
        self.hierarchy_bar(ui);

        let terrains: Vec<(String, bool)> =
            if self.active_terrain().is_some() && (playing || self.refresh_terrain_shown()) {
                self.ui
                    .terrain
                    .shown
                    .iter()
                    .flat_map(|s| &s.names)
                    .map(|n| (n.0.clone(), n.2))
                    .collect()
            } else {
                Vec::new()
            };
        // Something else selected lets the terrain go.
        if !self.ed.selection.is_empty() {
            self.ui.terrain.selected = false;
            self.ui.outline.mesh = None;
        }
        // As the Navigation tab has them. Of a file that cannot be read none
        // are known.
        let nav = self.nav_doc();
        let meshes = nav.meshes.iter().filter(|_| self.ui.nav.broken.is_none());
        let besides = Besides {
            terrains: terrains.iter().map(|t| t.0.clone()).collect(),
            meshes: meshes
                .map(|m| NavMesh {
                    id: m.id.clone(),
                    name: m.name.clone(),
                    colour: m.colour,
                })
                .collect(),
        };
        let edited = match &self.ui.nav.on {
            Some(On::Mesh(id)) if self.ui.nav.open => Some(id.clone()),
            _ => None,
        };
        self.ui
            .outline
            .refresh(&mut self.ed.world, &self.ui.filter, besides, playing);
        let o = &mut self.ui.outline;
        let mut scroll = None;
        if o.seen != self.ed.selection {
            o.seen.clone_from(&self.ed.selection);
            o.choose(&self.ed.selection);
            // Chosen in a view: open its folder and show its row.
            if let Some(&last) = o.seen.last().filter(|_| !playing) {
                if let Some(at) = o.node_of(last) {
                    if !o.searching() && o.open.reveal(&o.nodes, at) {
                        o.show_rows();
                    }
                    scroll = o.rows.binary_search(&(at as u32)).ok();
                }
            }
        }

        // A size under the panels' text, and no space between the rows.
        let font = qt::font(ui);
        let font = FontId::new(font.size - 1.5, font.family);
        let bold = FontId::new(font.size, qt::bold(ui).family);
        let small = FontId::new(font.size - 1.0, font.family.clone());
        let row_h = (font.size * 1.28).round().max(14.0);
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = egui::ScrollArea::vertical()
            .auto_shrink(false)
            .id_salt("hierarchy");
        if let Some(i) = scroll {
            // As little as shows it (a third down when it was out of view).
            let id = ui.make_persistent_id("hierarchy");
            let y = i as f32 * row_h;
            let now =
                egui::scroll_area::State::load(ui.ctx(), id).map_or(0.0, |s| s.clamped_offset().y);
            if y < now || y + row_h > now + ui.available_height() {
                area = area.vertical_scroll_offset((y - ui.available_height() / 3.0).max(0.0));
            }
        }
        // (row, clicked, right-clicked, double-clicked, on the triangle)
        let mut hit: Option<(usize, bool, bool, bool, bool)> = None;
        let mut act = None;
        let mut terrain_menu = None;
        let mut mesh_menu = None;
        self.ui.outline.find_chosen();
        let rows = std::mem::take(&mut self.ui.outline.rows);
        let nodes = std::mem::take(&mut self.ui.outline.nodes);
        if rows.is_empty() {
            let r = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), 24.0));
            qt::label(
                ui,
                r,
                if self.ui.outline.searching() {
                    "Nothing found"
                } else {
                    "The map is empty"
                },
                q.dim,
            );
        }
        area.show_rows(ui, row_h, rows.len(), |ui, range| {
            for k in range {
                let i = rows[k] as usize;
                let n = &nodes[i];
                let o = &self.ui.outline;
                let (r, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
                let p = ui.painter_at(r);
                let c = r.left_center();
                let (hidden, locked, tag) = match &n.item {
                    &Item::Object(ob) => {
                        let (hidden, locked, tag) = status(&self.ed, ob);
                        // A section switched off in the Sections tab.
                        let off = matches!(ob, ObjectRef::Brush(h) if self.ui.sections.hides(h));
                        (hidden || off, locked, tag)
                    }
                    &Item::Terrain(t) => (false, terrains.get(t).is_some_and(|t| t.1), None),
                    Item::Mesh(id) => {
                        let shown = nav.mesh(id).is_none_or(|m| m.visible);
                        (!shown && edited.as_ref() != Some(id), false, None)
                    }
                    _ => (false, false, None),
                };
                let sel = match &n.item {
                    Item::Object(ob) => o.chosen.contains(ob),
                    Item::Terrain(t) => self.ui.terrain.selected && self.ui.terrain.active == *t,
                    Item::Mesh(id) => edited.as_ref().or(o.mesh.as_ref()) == Some(id),
                    _ => false,
                };
                let opens = n.opens();
                let open = opens && (o.searching() || o.open.is_open(n));
                // A closed row that holds something chosen says so.
                let holds = opens && !open && o.holds_chosen(i, n.end);
                if sel {
                    p.rect_filled(r, 0.0, q.select);
                } else if resp.hovered() {
                    p.rect_filled(r, 0.0, q.field);
                }
                // The lines down from each row it is under.
                for d in 0..n.depth {
                    let x = (c.x + 7.0 + f32::from(d) * INDENT).round() + 0.5;
                    p.line_segment([pos2(x, r.min.y), pos2(x, r.max.y)], Stroke::new(1.0, LINE));
                }
                let mut x = c.x + 7.0 + f32::from(n.depth) * INDENT;
                if opens {
                    triangle(&p, pos2(x, c.y), open, if holds { q.accent } else { q.dim });
                    x += 9.0;
                } else {
                    // The branch to it.
                    let from = (x - INDENT).round() + 0.5;
                    p.line_segment(
                        [
                            pos2(from, c.y.round() + 0.5),
                            pos2(x - 4.0, c.y.round() + 0.5),
                        ],
                        Stroke::new(1.0, LINE),
                    );
                    x += 1.0;
                }
                let colour = egui::Rgba::from_rgb(n.colour[0], n.colour[1], n.colour[2]);
                let colour = {
                    let [a, b, c] = [colour.r(), colour.g(), colour.b()].map(|v| (v * 255.0) as u8);
                    Color32::from_rgb(a, b, c)
                };
                match n.item {
                    Item::Section => {}
                    Item::Group(_) => {
                        let b = Rect::from_center_size(pos2(x + 4.0, c.y), vec2(8.0, 8.0));
                        p.rect_stroke(b, 1.0, Stroke::new(1.5, colour), egui::StrokeKind::Inside);
                        x += 13.0;
                    }
                    Item::Object(ObjectRef::Thing(_)) => {
                        p.circle_filled(pos2(x + 4.0, c.y), 3.5, colour);
                        x += 12.0;
                    }
                    _ => {
                        p.rect_filled(
                            Rect::from_center_size(pos2(x + 4.0, c.y), vec2(7.0, 7.0)),
                            1.0,
                            colour,
                        );
                        x += 12.0;
                    }
                }
                // Right to left: how many, or its states.
                let mut right = r.max.x - 4.0;
                if opens {
                    let g = p.text(
                        pos2(right, c.y),
                        Align2::RIGHT_CENTER,
                        n.held.to_string(),
                        small.clone(),
                        if holds { q.accent } else { q.note },
                    );
                    right = g.min.x - 6.0;
                }
                if hidden {
                    eye(&p, pos2(right - 6.0, c.y));
                    right -= 16.0;
                }
                if locked {
                    padlock(&p, pos2(right - 5.0, c.y));
                    right -= 14.0;
                }
                if let Some(t) = tag {
                    p.circle_filled(pos2(right - 5.0, c.y), 4.0, t);
                    right -= 14.0;
                }
                let section = n.item == Item::Section;
                let ink = if hidden {
                    HIDDEN
                } else if section || sel {
                    Color32::WHITE
                } else {
                    q.text
                };
                let f = if section { bold.clone() } else { font.clone() };
                let cut = Rect::from_min_max(r.min, pos2(right, r.max.y));
                let cut_p = p.with_clip_rect(cut.intersect(p.clip_rect()));
                let g = cut_p.text(pos2(x, c.y), Align2::LEFT_CENTER, &n.label, f, ink);
                let resp = if let Item::Mesh(id) = &n.item {
                    let size = nav
                        .mesh(id)
                        .map_or((0, 0), |m| (m.nodes.len(), m.links.len()));
                    resp.on_hover_text(format!(
                        "{}{}: {}, {}. Double-click to edit it in Tools > Navigation",
                        n.label,
                        if nav.mesh(id).is_some_and(|m| m.scouted) { " (scouted)" } else { "" },
                        count(size.0, "node"),
                        count(size.1, "link")
                    ))
                } else if g.max.x > right {
                    resp.on_hover_text(&n.label)
                } else {
                    resp
                };

                let on_triangle =
                    opens && resp.interact_pointer_pos().is_some_and(|p| p.x < x - 1.0);
                if resp.clicked() || resp.secondary_clicked() || resp.double_clicked() {
                    hit = Some((
                        i,
                        resp.clicked(),
                        resp.secondary_clicked(),
                        resp.double_clicked(),
                        on_triangle,
                    ));
                }
                match n.item {
                    Item::Terrain(t) => {
                        resp.context_menu(|ui| {
                            terrain_menu = Some(t);
                            self.terrain_menu(ui, t, locked);
                        });
                    }
                    Item::Mesh(ref id) => {
                        let scouted = nav.mesh(id).is_some_and(|m| m.scouted);
                        resp.context_menu(|ui| {
                            qt::menu(ui);
                            if ui.button("Edit in Navigation").clicked() {
                                mesh_menu = Some((id.clone(), false));
                            }
                            let button = ui.add_enabled(scouted, egui::Button::new("Promote"));
                            let button = button.on_hover_text(crate::nav_panel::PROMOTE_TIP).on_disabled_hover_text("Only for a mesh that a scout made: this one is an ordinary mesh already");
                            if button.clicked() {
                                mesh_menu = Some((id.clone(), true));
                            }
                        });
                    }
                    Item::Object(_) | Item::Group(_) => {
                        resp.context_menu(|ui| {
                            let entries = fio_app::hierarchy_menu::build(
                                &self.ed.world,
                                &self.ui.view_filters,
                                &self.ui.hierarchy_targets,
                            );
                            if let Some(c) = hierarchy_ui::draw(ui, &entries) {
                                act = Some(c);
                            }
                        });
                    }
                    _ => {}
                }
            }
        });
        self.ui.outline.rows = rows;
        self.ui.outline.nodes = nodes;
        match mesh_menu {
            Some((id, true)) => self.nav_promote(&id),
            Some((id, false)) => self.nav_open_mesh(&id),
            None => {}
        }
        if let Some(t) = terrain_menu {
            self.ui.terrain.active = t;
        }
        if let Some((i, clicked, menu, twice, on_triangle)) = hit {
            self.hierarchy_hit(ui, i, clicked, menu, twice, on_triangle);
        }
        if let Some((a, checked)) = act {
            let targets = self.ui.hierarchy_targets.clone();
            self.run_hierarchy_act(targets, a, checked);
        }
    }

    fn hierarchy_hit(
        &mut self,
        ui: &Ui,
        i: usize,
        clicked: bool,
        menu: bool,
        twice: bool,
        on_triangle: bool,
    ) {
        let (add, range) = ui.input(|i| (i.modifiers.command, i.modifiers.shift));
        let o = &mut self.ui.outline;
        let node = o.nodes[i].clone();
        match node.item {
            Item::Terrain(t) => {
                self.select_terrain(t);
                if twice {
                    self.open_terrain_editor();
                }
            }
            Item::Mesh(id) => {
                self.ui.terrain.selected = false;
                self.edit(Command::Select(Vec::new()));
                if twice {
                    self.nav_open_mesh(&id);
                } else if self.ui.nav.open {
                    self.nav_edit_on(On::Mesh(id.clone()));
                }
                self.ui.outline.mesh = Some(id);
            }
            Item::Object(ob) if menu => {
                // The menu is for the chosen rows; an unchosen one is
                // chosen first.
                let targets = if o.chosen.contains(&ob) {
                    self.ed.selection.clone()
                } else {
                    vec![ob]
                };
                o.anchor = Some(ob);
                self.hierarchy_targets(targets);
            }
            Item::Object(ob) => {
                if twice {
                    self.focus_on(&[ob]);
                } else if range {
                    let rows = o.range_to(ob);
                    self.edit(Command::Select(rows));
                } else {
                    o.anchor = Some(ob);
                    self.edit(if add {
                        Command::ToggleSelected(ob)
                    } else {
                        Command::Select(vec![ob])
                    });
                }
                // Chosen here: the row is where it was clicked.
                self.ui.outline.seen.clone_from(&self.ed.selection);
                self.ui.outline.choose(&self.ed.selection);
            }
            Item::Group(_) if menu => {
                let all = o.under(i);
                self.hierarchy_targets(all);
            }
            Item::Group(_) if clicked && !on_triangle && !twice => {
                let all = o.under(i);
                self.edit(Command::Select(all));
                self.ui.outline.seen.clone_from(&self.ed.selection);
                self.ui.outline.choose(&self.ed.selection);
            }
            _ if menu => {}
            _ => {
                o.open.toggle(&node);
                o.show_rows();
            }
        }
    }

    fn hierarchy_targets(&mut self, targets: Vec<ObjectRef>) {
        if targets != self.ed.selection {
            self.edit(Command::Select(targets.clone()));
        }
        self.ui.outline.seen.clone_from(&self.ed.selection);
        self.ui.outline.choose(&targets);
        self.ui.hierarchy_targets = targets;
    }

    /// The search box, Match Whole Word and the order, on one line.
    fn hierarchy_bar(&mut self, ui: &mut Ui) {
        let q = qt::p();
        let h = (ui.text_style_height(&egui::TextStyle::Body) + 6.0).round();
        let r = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), h));
        ui.allocate_rect(r, Sense::hover());
        let sort = self.ui.outline.sort;
        let f = qt::font(ui);
        let f = FontId::new(f.size - 1.5, f.family);
        let short = |s: Sort| ["Made", "A-Z", "Type"][s as usize];
        let sort_w = Sort::ALL
            .iter()
            .map(|&s| qt::text_width(ui, short(s), &f))
            .fold(0.0, f32::max)
            + 10.0;
        let sort_r = Rect::from_min_max(pos2(r.max.x - sort_w, r.min.y), r.max);
        let field = Rect::from_min_max(r.min, pos2(sort_r.min.x - 3.0, r.max.y));
        // Match Whole Word stands in the box while there is something to match.
        let word_r = Rect::from_min_max(
            pos2(field.max.x - 36.0, r.min.y + 2.0),
            pos2(field.max.x - 18.0, r.max.y - 2.0),
        );

        let id = ui.scope_id().with("hierarchy-search");
        let clear = !self.ui.filter.is_empty();
        ui.painter().rect_filled(field, 2.0, q.field);
        let mut inner = field.shrink2(vec2(6.0, 0.0));
        inner.max.x -= if clear { 32.0 } else { 0.0 };
        let edit = egui::TextEdit::singleline(&mut self.ui.filter)
            .id(id)
            .hint_text("Search")
            .font(f.clone())
            .frame(egui::Frame::NONE)
            .align(egui::Align2::LEFT_CENTER);
        let resp = ui.put(inner, edit);
        if resp.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.ui.filter.clear();
        }
        if clear {
            let c = pos2(field.max.x - 10.0, field.center().y);
            let x = ui
                .interact(
                    Rect::from_center_size(c, vec2(16.0, h)),
                    id.with("clear"),
                    Sense::click(),
                )
                .on_hover_text("Clear");
            let s = Stroke::new(1.4, if x.hovered() { Color32::WHITE } else { q.dim });
            ui.painter()
                .line_segment([c + vec2(-3.5, -3.5), c + vec2(3.5, 3.5)], s);
            ui.painter()
                .line_segment([c + vec2(-3.5, 3.5), c + vec2(3.5, -3.5)], s);
            if x.clicked() {
                self.ui.filter.clear();
            }
        }
        let button = |ui: &mut Ui, r: Rect, salt: &str, text: &str, on: bool, tip: &str| {
            let resp = ui
                .interact(r, id.with(salt), Sense::click())
                .on_hover_text(tip);
            let fill = if on {
                q.accent
            } else if resp.hovered() {
                q.field_hover
            } else {
                q.field
            };
            ui.painter().rect_filled(r, 2.0, fill);
            ui.painter().text(
                r.center(),
                Align2::CENTER_CENTER,
                text,
                f.clone(),
                if on { Color32::WHITE } else { q.dim },
            );
            resp.clicked()
        };
        if clear
            && button(
                ui,
                word_r,
                "word",
                "W",
                self.ui.outline.whole_word,
                "Match whole word",
            )
        {
            self.ui.outline.whole_word ^= true;
        }
        if button(
            ui,
            sort_r,
            "sort",
            short(sort),
            false,
            "The order: as made, A to Z, or by type",
        ) {
            self.ui.outline.sort = sort.next();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tree kept over any edits is the one built from every object read
    /// anew, and an edit that shows nowhere in it leaves it as it is.
    #[test]
    fn the_tree_kept_is_the_one_built_anew() {
        let mut seed = 0x9E3779B97F4A7C15u64;
        let mut below = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as usize % n
        };
        let obj = |text: &str| fio_json::parse(text).unwrap().as_object().unwrap().clone();
        let hills = || Besides {
            terrains: vec!["Hills".into()],
            ..Besides::default()
        };
        let mut w = World::new();
        let mut o = Outline::default();
        let (mut search, mut named, mut quiet) = ("", 0, 0);
        for step in 0..4000 {
            let brush = (!w.brushes.is_empty()).then(|| w.brushes.handle(below(w.brushes.len())));
            let thing = (!w.things.is_empty()).then(|| w.things.handle(below(w.things.len())));
            let name = [
                Value::from(["Wall", "door", "a lamp", "Exit"][below(4)]),
                Value::from(""),
                Value::Int(7),
                Value::Str(format!("n{step}")),
            ][below(4)]
            .clone();
            let on = Value::Bool(below(3) > 0);
            let group = Value::from(["", "Table", "Chair", " Table "][below(4)]);
            let built = o.rebuilt;
            match (below(16), brush, thing) {
                (0 | 1, ..) => {
                    let more = [
                        "",
                        r#","is_trigger":true"#,
                        r#","is_door":true"#,
                        r#","patch":{"width":3,"height":3}"#,
                    ][below(4)];
                    w.insert_brush_at(
                        below(30),
                        obj(&format!(r#"{{"pos":[0,0,0],"size":[8,8,8]{more}}}"#)),
                    );
                }
                (2 | 3, ..) => {
                    let kind = [
                        "light",
                        "player_start",
                        "playerstart",
                        "monster",
                        "prop_physics",
                        "levelchanger",
                    ][below(6)];
                    w.insert_thing_record_at(
                        below(30),
                        &obj(&format!(
                            r#"{{"type":"{kind}","pos":[0,0,0],"properties":{{"type":"{kind}"}}}}"#
                        )),
                    );
                }
                (4, Some(h), _) if below(2) == 0 => {
                    let _ = w.remove_brush(h);
                }
                (5, _, Some(h)) if below(2) == 0 => {
                    let _ = w.remove_thing(h);
                }
                (6 | 7, Some(h), _) => named += usize::from(w.set_brush_field(h, "name", name)),
                (8 | 9, _, Some(h)) => named += usize::from(w.set_thing_property(h, "name", name)),
                (10, Some(h), _) => {
                    let _ = w.set_brush_field(
                        h,
                        [
                            "is_trigger",
                            "is_door",
                            "is_water",
                            "hidden",
                            "is_physics",
                            "color",
                        ][below(6)],
                        on,
                    );
                }
                (11, _, Some(h)) => {
                    let _ = w.set_thing_property(h, ["hidden", "color"][below(2)], on);
                }
                (12, Some(h), _) => {
                    let _ = w.set_brush_field(h, "brush_group", group);
                }
                (13, _, Some(h)) => {
                    let _ = w.set_thing_property(h, "brush_group", group);
                }
                (14, ..) if below(8) == 0 => match below(3) {
                    0 => o.sort = o.sort.next(),
                    1 => o.whole_word ^= true,
                    _ => search = ["", "", "door", "brush 1", "exit"][below(5)],
                },
                (15, Some(b), Some(t)) if o.built.is_some() => {
                    w.set_brush_field(b, "note", Value::Int(step));
                    w.set_thing_property(t, "radius", Value::Int(step));
                    o.refresh(&mut w, search, hills(), false);
                    assert_eq!(o.rebuilt, built, "{step}: nothing it shows");
                    quiet += 1;
                }
                _ => {}
            }
            o.refresh(&mut w, search, hills(), false);
            let found: Option<HashSet<ObjectRef>> = (!search.is_empty()).then(|| {
                hierarchy::find(&w, search, o.whole_word)
                    .into_iter()
                    .collect()
            });
            assert_eq!(
                o.nodes,
                tree::build(&Objects::read(&w), &w, o.sort, &hills(), found.as_ref()),
                "{step}"
            );
            // Which rows hold the chosen, looked for once.
            if let Some(h) = w.things.len().checked_sub(1).map(|r| w.things.handle(r)) {
                o.choose(&[ObjectRef::Thing(h)]);
            }
            o.find_chosen();
            for (i, n) in o.nodes.iter().enumerate().filter(|(_, n)| n.opens()) {
                assert_eq!(
                    o.holds_chosen(i, n.end),
                    o.under(i).iter().any(|u| o.chosen.contains(u)),
                    "{step} {i}"
                );
            }
        }
        assert!(
            named > 300 && quiet > 100 && o.rebuilt < 3500,
            "{named} {quiet} {}",
            o.rebuilt
        );
    }
}

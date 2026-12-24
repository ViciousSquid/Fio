//! The Scene Hierarchy's tree, drawn (`fio_app::hierarchy_tree`): one line a
//! row, only the rows in view laid out.

use std::collections::HashSet;

use super::{hierarchy_ui, App};
use crate::qt;
use egui::{pos2, vec2, Align2, Color32, FontId, Key, Rect, Sense, Stroke, Ui};
use fio_app::hierarchy::{self, Sort};
use fio_app::hierarchy_menu::{TAG_KEY, THING_TAG_KEY};
use fio_app::hierarchy_tree::{self as tree, Item, Node, Open};
use fio_editor::{Command, Editor};
use fio_json::Value;
use fio_world::journal::{Cursor, Drained, STATE};
use fio_world::ObjectRef;

const INDENT: f32 = 12.0;
const HIDDEN: Color32 = Color32::from_rgb(0xFF, 0xAC, 0x1C);
const LINE: Color32 = Color32::from_rgb(0x3a, 0x44, 0x56);

/// The tree and what is open in it; rebuilt only when the journals report a
/// structural or naming change (STATE) or what is asked of it changes.
/// Movement and idle frames cost nothing.
#[derive(Default)]
pub(crate) struct Outline {
    cursors: Option<(Cursor, Cursor)>,
    nodes: Vec<Node>,
    rows: Vec<u32>,
    open: Open,
    sort: Sort,
    whole_word: bool,
    /// What the tree was last built from.
    built: Option<(String, Sort, bool, Vec<String>)>,
    /// The selection last seen: a new one made elsewhere is scrolled to.
    seen: Vec<ObjectRef>,
    chosen: HashSet<ObjectRef>,
    /// Where a Shift+click's range starts.
    anchor: Option<ObjectRef>,
    pub rebuilt: usize,
}

impl Outline {
    fn refresh(&mut self, ed: &mut Editor, search: &str, terrains: Vec<String>, playing: bool) {
        // Play's writes rename nothing; its end is seen here as one change.
        if playing && self.built.is_some() {
            return;
        }
        let mut stale = match self.cursors {
            None => {
                self.cursors = Some((
                    ed.world.subscribe_things(STATE),
                    ed.world.subscribe_brushes(STATE),
                ));
                true
            }
            Some((t, b)) => [ed.world.drain_things(t), ed.world.drain_brushes(b)]
                .into_iter()
                .fold(false, |s, d| {
                    s | !matches!(d, Drained::Rows(r) if r.is_empty())
                }),
        };
        let asked = (
            search.trim().to_string(),
            self.sort,
            self.whole_word,
            terrains,
        );
        stale |= self.built.as_ref() != Some(&asked);
        if !stale {
            return;
        }
        let found: Option<HashSet<ObjectRef>> = (!asked.0.is_empty()).then(|| {
            hierarchy::find(&ed.world, &asked.0, asked.2)
                .into_iter()
                .collect()
        });
        self.nodes = tree::build(&ed.world, self.sort, &asked.3, found.as_ref());
        self.built = Some(asked);
        self.rebuilt += 1;
        self.show_rows();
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
    pub(super) fn outliner(&mut self, ui: &mut Ui) {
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
        }
        let names = terrains.iter().map(|t| t.0.clone()).collect();
        self.ui
            .outline
            .refresh(&mut self.ed, &self.ui.filter, names, playing);
        let o = &mut self.ui.outline;
        let mut scroll = None;
        if o.seen != self.ed.selection {
            o.seen.clone_from(&self.ed.selection);
            o.chosen = o.seen.iter().copied().collect();
            // Chosen in a view: open its folder and show its row.
            if let Some(&last) = o.seen.last().filter(|_| !playing) {
                if let Some(at) = o.nodes.iter().position(|n| n.item == Item::Object(last)) {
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
                let (hidden, locked, tag) = match n.item {
                    Item::Object(ob) => status(&self.ed, ob),
                    Item::Terrain(t) => (false, terrains.get(t).is_some_and(|t| t.1), None),
                    _ => (false, false, None),
                };
                let sel = match n.item {
                    Item::Object(ob) => o.chosen.contains(&ob),
                    Item::Terrain(t) => self.ui.terrain.selected && self.ui.terrain.active == t,
                    _ => false,
                };
                let opens = n.opens();
                let open = opens && (o.searching() || o.open.is_open(n));
                // A closed row that holds something chosen says so.
                let holds = opens && !open && !o.chosen.is_empty() && {
                    let under = &nodes[i + 1..n.end as usize];
                    under
                        .iter()
                        .any(|n| matches!(n.item, Item::Object(ob) if o.chosen.contains(&ob)))
                };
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
                let resp = if g.max.x > right {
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
                self.ui.outline.chosen = self.ed.selection.iter().copied().collect();
            }
            Item::Group(_) if menu => {
                let all = o.under(i);
                self.hierarchy_targets(all);
            }
            Item::Group(_) if clicked && !on_triangle && !twice => {
                let all = o.under(i);
                self.edit(Command::Select(all));
                self.ui.outline.seen.clone_from(&self.ed.selection);
                self.ui.outline.chosen = self.ed.selection.iter().copied().collect();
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
        self.ui.outline.chosen = targets.iter().copied().collect();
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

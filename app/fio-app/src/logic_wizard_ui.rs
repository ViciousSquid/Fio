//! The Logic Wizard (`editor/logic_wizard.py`'s `LogicWizard`), Tools >
//! Logic Wizard… (Ctrl+Shift+W) and the Logic Graph's Wizard… button: a
//! scenario, an entity for each of its roles, the options, and what will be
//! made. The scenarios are `fio_app::logic_wizard`.
//!
//! Nothing is in the map before the last page: an entity made here is held
//! until then, so Cancel leaves the map as it was, and what is added is one
//! undo step. With the graph open its wires go there, to be applied or not;
//! else they are written to the map with the entities, and the graph opens
//! to show them.

use crate::logic_graph_ui::message;
use crate::qt::{self, ShowDialog};
use crate::App;
use egui::{pos2, vec2, Align2, Color32, FontFamily, FontId, Id, Key, Modifiers, Rect, Sense, Stroke, StrokeKind};
use fio_app::logic_graph::{connections_of, id_of, name_of};
use fio_app::logic_wizard::{brush_record, candidates, factory, position, Factory, Scenario, SCENARIOS};
use fio_editor::{Command, Outcome};
use fio_json::{Map, Value};
use fio_logic::connection::OutputConnection;
use fio_world::ObjectRef;

const SIZE: egui::Vec2 = vec2(700.0, 590.0);
const WIRES: Color32 = Color32::from_rgb(0x80, 0xc0, 0xff);

/// What a role may be: something in the map, or made here and not in it yet.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pick {
    There(ObjectRef),
    New(usize),
}

#[derive(Default)]
pub(crate) struct LogicWizard {
    pub open: bool,
    pub(crate) page: usize,
    pub(crate) row: usize,
    /// Each role's choices and names, and the one chosen; none: nothing of
    /// its type yet.
    picks: Vec<Vec<(Pick, String)>>,
    chosen: Vec<usize>,
    /// The records made here, brushes or entities.
    made: Vec<(bool, Map)>,
    pub(crate) delay: f64,
    pub(crate) once: bool,
    /// The scenario's own fire-once box.
    pub(crate) own_once: bool,
    /// The last message, once finished.
    pub(crate) said: Option<(&'static str, String)>,
    warning: Option<String>,
    /// The list scrolls to the chosen scenario.
    scroll: bool,
}

fn sid(salt: impl std::hash::Hash + std::fmt::Debug) -> Id {
    Id::NULL.with(egui::IdSalt::new(("logic-wizard", salt)))
}

fn mono(ui: &egui::Ui) -> FontId {
    FontId::new(qt::font(ui).size, FontFamily::Monospace)
}

impl LogicWizard {
    fn scenario(&self) -> &'static Scenario {
        &SCENARIOS[self.row.min(SCENARIOS.len() - 1)]
    }

    fn pick(&self, role: usize) -> Option<&(Pick, String)> {
        self.picks.get(role)?.get(*self.chosen.get(role)?)
    }

    fn role_index(&self, id: &str) -> usize {
        self.scenario().roles.iter().position(|r| r.id == id).unwrap_or(usize::MAX)
    }

    /// Whether Next (or Add to Graph) may be pressed.
    fn complete(&self) -> bool {
        self.page != 1 || (0..self.scenario().roles.len()).all(|r| self.pick(r).is_some())
    }

    fn fires_once(&self) -> bool {
        if self.scenario().once.is_some() { self.own_once } else { self.once }
    }

    /// Choose a scenario (a click, or a test's).
    pub(crate) fn choose(&mut self, row: usize) {
        self.row = row;
    }
}

impl App {
    /// Open the wizard on its first page.
    pub(crate) fn open_logic_wizard(&mut self) {
        self.ui.logic_wizard = LogicWizard { open: true, scroll: true, ..Default::default() };
    }

    /// `initializePage` of the page now shown, reached with Next.
    fn enter_wizard_page(&mut self) {
        let w = &mut self.ui.logic_wizard;
        let sc = w.scenario();
        match w.page {
            1 => {
                w.picks = sc
                    .roles
                    .iter()
                    .map(|r| {
                        let mut all: Vec<(Pick, String)> = candidates(&self.ed.world, r.kind)
                            .into_iter()
                            .map(|(o, n)| (Pick::There(o), n))
                            .collect();
                        for (i, (brush, rec)) in w.made.iter().enumerate() {
                            if made_kind(*brush, rec) == r.kind {
                                all.push((Pick::New(i), made_name(*brush, rec)));
                            }
                        }
                        all
                    })
                    .collect();
                w.chosen = vec![0; sc.roles.len()];
            }
            2 => w.own_once = sc.once.is_some_and(|o| o.default),
            _ => {}
        }
    }

    pub(crate) fn wizard_next(&mut self) {
        if !self.ui.logic_wizard.complete() {
            return;
        }
        if self.ui.logic_wizard.page == 3 {
            self.finish_logic_wizard();
        } else {
            self.ui.logic_wizard.page += 1;
            self.enter_wizard_page();
        }
    }

    /// "+ Create": something for a role with nothing to choose
    /// (`_create_entity`), held here until the wizard is finished.
    pub(crate) fn wizard_create(&mut self, role: usize) {
        let r = self.ui.logic_wizard.scenario().roles[role];
        let pos = position(&r, self.ui.logic_wizard.made.len());
        let made = match factory(r.kind) {
            None => Err(format!("Don't know how to create entities of type '{}'.", r.kind)),
            Some(Factory::Entity(class)) => {
                self.ed.new_thing_record(class, &pos).map(|rec| (false, rec)).map_err(|_| format!("Thing class '{class}' not found."))
            }
            Some(Factory::Brush) => {
                // `<type>_<how many brushes there are, with it>`, the next
                // free one if that is taken.
                let held = self.ui.logic_wizard.made.iter().filter(|m| m.0).count();
                let mut n = self.ed.world.brushes.len() + held + 1;
                let taken = |name: &str| {
                    self.ed.world.brushes.records.iter().any(|b| b.get("name").and_then(Value::as_str) == Some(name))
                };
                while taken(&format!("{}_{n}", r.kind)) {
                    n += 1;
                }
                let id = self.ed.cx.ids.new_id();
                Ok((true, brush_record(r.kind, &id, &format!("{}_{n}", r.kind), pos)))
            }
        };
        let w = &mut self.ui.logic_wizard;
        match made {
            Ok((brush, rec)) => {
                let name = made_name(brush, &rec);
                w.made.push((brush, rec));
                w.picks[role].push((Pick::New(w.made.len() - 1), name));
                w.chosen[role] = w.picks[role].len() - 1;
            }
            Err(why) => w.warning = Some(why),
        }
    }

    /// Add to Graph (`LogicWizard._apply`).
    pub(crate) fn finish_logic_wizard(&mut self) {
        let w = &mut self.ui.logic_wizard;
        let sc = w.scenario();
        let (delay, once) = (w.delay, w.fires_once());
        let picks: Vec<Option<Pick>> = (0..sc.roles.len()).map(|r| w.pick(r).map(|p| p.0)).collect();
        // Only what a role took is added.
        let mut made: Vec<Option<(bool, Map)>> = std::mem::take(&mut w.made).into_iter().map(Some).collect();
        for (i, m) in made.iter_mut().enumerate() {
            if !picks.contains(&Some(Pick::New(i))) {
                *m = None;
            }
        }
        let wires: Vec<(Pick, Pick, &str, &str)> = sc
            .wiring
            .iter()
            .filter_map(|x| {
                let of = |role: &str| picks.get(w.role_index(role)).copied().flatten();
                Some((of(x.source)?, of(x.target)?, x.output, x.input))
            })
            .collect();
        let label = format!("Logic Wizard: {}", sc.title);
        let to_graph = self.ui.logic_graph.open && self.ui.logic_graph.graph.is_some();
        let mut added = 0;
        if to_graph {
            let refs = self.add_wizard_records(&label, &made);
            let object = |p: Pick| match p {
                Pick::There(o) => Some(o),
                Pick::New(i) => refs[i],
            };
            let wires: Vec<_> = wires.iter().filter_map(|w| Some((object(w.0)?, object(w.1)?, w.2, w.3))).collect();
            added = self.wizard_wires_to_graph(&refs.iter().flatten().copied().collect::<Vec<_>>(), &wires, delay, once);
        } else {
            // The connections go into the map with the entities.
            let mut lists: Vec<(Pick, Vec<Value>)> = Vec::new();
            for &(src, dst, output, input) in &wires {
                let (name, id) = match dst {
                    Pick::There(o) => (name_of(&self.ed.world, o), id_of(&self.ed.world, o)),
                    Pick::New(i) => {
                        let (brush, rec) = made[i].as_ref().expect("a chosen record");
                        (made_name(*brush, rec), made_text(*brush, rec, "id"))
                    }
                };
                let c = OutputConnection::new(output, &name, input).with_delay(delay).with_fire_once(once).with_target_id(&id);
                let at = lists.iter().position(|l| l.0 == src).unwrap_or_else(|| {
                    let had = match src {
                        Pick::There(o) => connections_of(&self.ed.world, o),
                        Pick::New(_) => Vec::new(),
                    };
                    lists.push((src, had));
                    lists.len() - 1
                });
                let c = Value::Object(c.to_dict());
                if !lists[at].1.contains(&c) {
                    lists[at].1.push(c);
                }
                added += 1;
            }
            let mut commands = Vec::new();
            for (src, io) in lists {
                match src {
                    Pick::There(object) => commands.push(Command::SetConnections { object, label: label.clone(), io }),
                    Pick::New(i) => {
                        let (_, rec) = made[i].as_mut().expect("a chosen record");
                        rec.insert("io_connections", Value::Array(io));
                    }
                }
            }
            let (brushes, things) = split(&made);
            commands.insert(0, Command::AddRecords { label: label.clone(), brushes, things });
            self.edit_now(Command::Together { label, commands });
        }
        self.ui.logic_wizard.said = Some(if added == 0 {
            (
                "Nothing added",
                "No connections could be created.\nMake sure the selected entities have the required pins available\n\
                 and that entity names are not empty."
                    .into(),
            )
        } else if to_graph {
            (
                "Wizard complete",
                format!("{added} connection(s) added.\n\nPress Apply in the Logic Graph Editor to save them to the map."),
            )
        } else {
            (
                "Wizard complete",
                format!("{added} connection(s) saved directly to entities.\n\nOpen the Logic Graph to review them visually."),
            )
        });
        self.ui.logic_wizard.open = false;
        // The graph shows what was made.
        self.open_logic_graph();
    }

    /// The records made here put in the map, one step; each one's object.
    fn add_wizard_records(&mut self, label: &str, made: &[Option<(bool, Map)>]) -> Vec<Option<ObjectRef>> {
        let (brushes, things) = split(made);
        let mut refs = vec![None; made.len()];
        if brushes.is_empty() && things.is_empty() {
            return refs;
        }
        let nb = brushes.len();
        if let Outcome::Made(objects) = self.edit_now(Command::AddRecords { label: label.into(), brushes, things }) {
            let (mut b, mut t) = (0, nb);
            for (r, m) in refs.iter_mut().zip(made) {
                let Some((brush, _)) = m else { continue };
                let k = if *brush { &mut b } else { &mut t };
                *r = objects.get(*k).copied();
                *k += 1;
            }
        }
        refs
    }

    pub(crate) fn logic_wizard_window(&mut self, ctx: &egui::Context) {
        if self.playing() {
            return;
        }
        if let Some((title, text)) = self.ui.logic_wizard.said.clone() {
            if message(ctx, title, &text, &["OK"]).is_some() {
                self.ui.logic_wizard.said = None;
            }
            return;
        }
        if !self.ui.logic_wizard.open {
            return;
        }
        let mut go = 0i32;
        let mut cancel = false;
        egui::Modal::new(sid("window")).show_dialog(ctx, |ui| {
            let (r, _) = ui.allocate_exact_size(SIZE.min(ctx.content_rect().size() - vec2(40.0, 60.0)), Sense::hover());
            let f = qt::font(ui);
            let q = qt::p();
            let (title, about) = match self.ui.logic_wizard.page {
                0 => (
                    "Choose a Scenario",
                    "Select a pre-built wiring pattern. You will pick the specific entities on the next page.".to_string(),
                ),
                1 => {
                    let sc = self.ui.logic_wizard.scenario();
                    ("Pick Entities", format!("Scenario: {}\nChoose an entity for each role below.", sc.title))
                }
                2 => ("Connection Options", "Fine-tune the behaviour of the connections.".into()),
                _ => ("Summary", "Review the connections that will be added to the Logic Graph.".into()),
            };
            let head = Rect::from_min_size(r.min, vec2(r.width(), f.size * 4.2));
            ui.painter().text(head.min, Align2::LEFT_TOP, "Logic Wizard", FontId::new(f.size * 0.9, f.family.clone()), q.dim);
            let big = FontId::new(f.size * 1.3, FontFamily::Name("bold".into()));
            ui.painter().text(head.min + vec2(0.0, f.size * 1.3), Align2::LEFT_TOP, title, big, Color32::WHITE);
            let top = head.min.y + f.size * 3.2;
            let mut y = top;
            for line in about.lines() {
                y += qt::note(ui, Rect::from_min_size(pos2(r.min.x, y), vec2(r.width(), f.size * 1.5)), line, q.dim);
            }
            let foot = Rect::from_min_max(pos2(r.min.x, r.max.y - 34.0), r.max);
            let body = Rect::from_min_max(pos2(r.min.x, y + 10.0), pos2(r.max.x, foot.min.y - 12.0));
            match self.ui.logic_wizard.page {
                0 => self.wizard_scenarios(ui, body),
                1 => self.wizard_entities(ui, body),
                2 => self.wizard_options(ui, body),
                _ => self.wizard_summary(ui, body),
            }
            // Back, Next (or Add to Graph) and Cancel, at the right.
            let w = &self.ui.logic_wizard;
            let last = w.page == 3;
            let mut x = foot.max.x;
            let mut slot = |w: f32| {
                let b = Rect::from_min_max(pos2(x - w, foot.min.y), pos2(x, foot.max.y));
                x -= w + 8.0;
                b
            };
            cancel = qt::button(ui, slot(90.0), sid("cancel"), "Cancel", false).clicked();
            let next = if last { "Add to Graph" } else { "Next  \u{203a}" };
            let b = slot(140.0);
            if w.complete() {
                if qt::button(ui, b, sid("next"), next, true).clicked() {
                    go = 1;
                }
            } else {
                ui.painter().rect_filled(b, 0.0, q.field_down);
                ui.painter().text(b.center(), Align2::CENTER_CENTER, next, f.clone(), q.note);
                ui.interact(b, sid("next-off"), Sense::hover()).on_hover_text("Choose or create an entity for every role first");
            }
            if w.page > 0 && qt::button(ui, slot(100.0), sid("back"), "\u{2039}  Back", false).clicked() {
                go = -1;
            }
        });
        if let Some(why) = self.ui.logic_wizard.warning.clone() {
            if message(ctx, "Cannot create", &why, &["OK"]).is_some() {
                self.ui.logic_wizard.warning = None;
            }
            return;
        }
        let popup = egui::Popup::is_any_open(ctx);
        ctx.input_mut(|i| {
            if popup {
            } else if i.consume_key(Modifiers::NONE, Key::Escape) {
                cancel = true;
            } else if i.consume_key(Modifiers::NONE, Key::Enter) {
                go = 1;
            }
        });
        if cancel {
            self.ui.logic_wizard = LogicWizard::default();
        } else if go > 0 {
            self.wizard_next();
        } else if go < 0 {
            self.ui.logic_wizard.page -= 1;
        }
    }

    fn wizard_scenarios(&mut self, ui: &mut egui::Ui, r: Rect) {
        let q = qt::p();
        let f = qt::font(ui);
        let w = &mut self.ui.logic_wizard;
        let (wires_h, desc_h) = (150.0, 74.0);
        let list = Rect::from_min_max(r.min, pos2(r.max.x, r.max.y - wires_h - desc_h - 16.0));
        ui.painter().rect_filled(list, 0.0, q.field_down);
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(list.shrink(2.0)));
        let scroll = std::mem::take(&mut w.scroll);
        egui::ScrollArea::vertical().id_salt(sid("list")).auto_shrink([false, false]).show(&mut inner, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, sc) in SCENARIOS.iter().enumerate() {
                let (row, resp) = ui.allocate_exact_size(vec2(ui.available_width(), f.size + 18.0), Sense::click());
                if i == w.row {
                    ui.painter().rect_filled(row, 0.0, q.select);
                    let bar = Rect::from_min_size(row.min, vec2(3.0, row.height()));
                    ui.painter().rect_filled(bar, 0.0, q.accent);
                    if scroll {
                        resp.scroll_to_me(None);
                    }
                } else if resp.hovered() {
                    ui.painter().rect_filled(row, 0.0, q.field_hover);
                }
                let ink = if i == w.row { Color32::WHITE } else { q.text };
                ui.painter().text(row.left_center() + vec2(14.0, 0.0), Align2::LEFT_CENTER, sc.title, f.clone(), ink);
                if resp.on_hover_text(sc.desc).clicked() {
                    w.choose(i);
                }
            }
        });
        let sc = w.scenario();
        let desc = Rect::from_min_size(pos2(r.min.x, list.max.y + 8.0), vec2(r.width(), desc_h));
        qt::group_frame(ui, desc, "Description", q.border);
        let at = Rect::from_min_max(desc.min + vec2(qt::GROUP_LEFT, qt::GROUP_TOP + 6.0), desc.max);
        ui.painter().text(at.min, Align2::LEFT_TOP, sc.short, f.clone(), q.dim);
        ui.interact(desc, sid("desc"), Sense::hover()).on_hover_text(sc.desc);
        let wires = Rect::from_min_size(pos2(r.min.x, desc.max.y + 8.0), vec2(r.width(), wires_h));
        qt::group_frame(ui, wires, "Connections that will be created", q.border);
        let inner = Rect::from_min_max(wires.min + vec2(qt::GROUP_LEFT, qt::GROUP_TOP + 4.0), wires.max - vec2(6.0, 6.0));
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(inner));
        egui::ScrollArea::vertical().id_salt(sid("wires")).auto_shrink([false, false]).show(&mut inner, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for x in sc.wiring {
                let t = format!("{}.{}  \u{2192}  {}.{}", x.source, x.output, x.target, x.input);
                ui.label(egui::RichText::new(t).font(mono(ui)).color(WIRES));
            }
        });
    }

    fn wizard_entities(&mut self, ui: &mut egui::Ui, r: Rect) {
        let q = qt::p();
        let f = qt::font(ui);
        let sc = self.ui.logic_wizard.scenario();
        let row_h = f.size * 2.0 + 16.0;
        let h = (qt::GROUP_TOP + 10.0 + row_h * sc.roles.len() as f32 + 8.0).min(r.height());
        let group = Rect::from_min_size(r.min, vec2(r.width(), h));
        qt::group_frame(ui, group, "Roles", q.border);
        let mut create = None;
        let small = FontId::new(f.size * 0.85, f.family.clone());
        for (i, role) in sc.roles.iter().enumerate() {
            let w = &mut self.ui.logic_wizard;
            let y = group.min.y + qt::GROUP_TOP + 10.0 + i as f32 * row_h;
            let left = group.min.x + qt::GROUP_LEFT;
            let split = group.min.x + group.width() * 0.5;
            let clip = Rect::from_min_max(pos2(left, y), pos2(split - 8.0, y + row_h));
            let p = ui.painter().with_clip_rect(clip);
            p.text(pos2(left, y), Align2::LEFT_TOP, role.desc, qt::bold(ui), q.text);
            p.text(pos2(left, y + f.size * 1.25), Align2::LEFT_TOP, format!("type: {}", role.kind), small.clone(), q.note);
            let field = Rect::from_min_max(pos2(split, y), pos2(group.max.x - 12.0, y + 28.0));
            let names: Vec<&str> = w.picks[i].iter().map(|p| p.1.as_str()).collect();
            if names.is_empty() {
                let text = format!("+ Create {}", role.kind);
                let bw = qt::text_width(ui, &text, &f) + 28.0;
                let none = Rect::from_min_max(field.min, pos2(field.max.x - bw - 8.0, field.max.y));
                ui.painter().rect_filled(none, 0.0, q.field_down);
                ui.painter().with_clip_rect(none).text(
                    none.left_center() + vec2(8.0, 0.0),
                    Align2::LEFT_CENTER,
                    format!("\u{26a0}  No '{}' entities", role.kind),
                    f.clone(),
                    q.note,
                );
                let b = Rect::from_min_max(pos2(none.max.x + 8.0, field.min.y), field.max);
                if qt::button(ui, b, sid(("create", i)), &text, false)
                    .on_hover_text(format!("Create a new {} entity and add it to the scene.", role.kind))
                    .clicked()
                {
                    create = Some(i);
                }
            } else {
                qt::combo(ui, field, sid(("role", i)), &mut w.chosen[i], &names);
            }
        }
        if let Some(i) = create {
            self.wizard_create(i);
        }
    }

    fn wizard_options(&mut self, ui: &mut egui::Ui, r: Rect) {
        let q = qt::p();
        let w = &mut self.ui.logic_wizard;
        let group = Rect::from_min_size(r.min, vec2(r.width(), qt::GROUP_TOP + 84.0));
        qt::group_frame(ui, group, "Global Options", q.border);
        let (left, field) = (group.min.x + qt::GROUP_LEFT, group.min.x + 170.0);
        let y = group.min.y + qt::GROUP_TOP + 10.0;
        qt::label(ui, Rect::from_min_size(pos2(left, y), vec2(150.0, 26.0)), "Trigger delay:", q.text);
        ui.put(
            Rect::from_min_size(pos2(field, y), vec2(110.0, 26.0)),
            egui::DragValue::new(&mut w.delay).range(0.0..=60.0).speed(0.25).fixed_decimals(2).suffix(" sec"),
        );
        let at = Rect::from_min_size(pos2(field, y + 34.0), vec2(group.max.x - field, 26.0));
        qt::check(ui, at, sid("once"), &mut w.once, "Connections fire only once per play session");
        if let Some(o) = w.scenario().once {
            let group = Rect::from_min_size(pos2(r.min.x, group.max.y + 12.0), vec2(r.width(), qt::GROUP_TOP + 50.0));
            qt::group_frame(ui, group, "Scenario Options", q.border);
            let y = group.min.y + qt::GROUP_TOP + 10.0;
            qt::label(ui, Rect::from_min_size(pos2(left, y), vec2(150.0, 26.0)), &format!("{}:", o.label), q.text);
            let at = Rect::from_min_size(pos2(field, y), vec2(group.max.x - field, 26.0));
            qt::check(ui, at, sid("own-once"), &mut w.own_once, o.help);
        }
    }

    fn wizard_summary(&mut self, ui: &mut egui::Ui, r: Rect) {
        let q = qt::p();
        let w = &self.ui.logic_wizard;
        let sc = w.scenario();
        let f = mono(ui);
        let bold = FontId::new(f.size, FontFamily::Name("mono-bold".into()));
        let ink = Color32::from_rgb(0xb0, 0xe0, 0xff);
        let mut job = egui::text::LayoutJob::default();
        let mut put = |t: &str, font: &FontId, color| {
            job.append(t, 0.0, egui::TextFormat { font_id: font.clone(), color, ..Default::default() });
        };
        put(sc.title, &bold, Color32::WHITE);
        put("\n", &f, ink);
        let mut extras = Vec::new();
        if w.delay > 0.0 {
            extras.push(format!("delay {:.2}s", w.delay));
        }
        if w.fires_once() {
            extras.push("fire once".into());
        }
        for x in sc.wiring {
            let name = |role: &str| w.pick(w.role_index(role)).map(|p| p.1.as_str()).unwrap_or("");
            put(&format!("\n{}", name(x.source)), &f, ink);
            put(&format!(".{}", x.output), &bold, ink);
            put(&format!("  \u{2192}  {}", name(x.target)), &f, ink);
            put(&format!(".{}", x.input), &bold, ink);
            if !extras.is_empty() {
                put(&format!("  ({})", extras.join(", ")), &f, Color32::from_gray(0x99));
            }
        }
        job.wrap.max_width = r.width() - 28.0;
        let galley = ui.painter().layout_job(job);
        let b = Rect::from_min_size(r.min, vec2(r.width(), (galley.size().y + 28.0).min(r.height() - 60.0)));
        ui.painter().rect_filled(b, 0.0, Color32::from_rgb(0x1a, 0x1a, 0x22));
        ui.painter().rect_stroke(b, 0.0, Stroke::new(1.0, Color32::from_rgb(0x3a, 0x3a, 0x50)), StrokeKind::Inside);
        ui.painter().with_clip_rect(b).galley(b.min + vec2(14.0, 14.0), galley, ink);
        qt::note(
            ui,
            Rect::from_min_size(pos2(r.min.x, b.max.y + 10.0), vec2(r.width(), 50.0)),
            "Connections will be saved directly to entities if the Logic Graph is not open, or added to the graph \
             for review otherwise.",
            q.note,
        );
    }
}

/// A field of a record made here (an entity's are its properties').
fn made_text(brush: bool, rec: &Map, key: &str) -> String {
    let held = if brush { rec.get(key) } else { rec.get("properties").and_then(|p| p.get(key)) };
    held.and_then(Value::as_str).unwrap_or("").to_string()
}

fn made_name(brush: bool, rec: &Map) -> String {
    made_text(brush, rec, "name")
}

fn made_kind(brush: bool, rec: &Map) -> String {
    if brush {
        fio_app::logic_graph::record_io_type(rec)
    } else {
        rec.get("type").and_then(Value::as_str).unwrap_or("").to_string()
    }
}

fn split(made: &[Option<(bool, Map)>]) -> (Vec<Map>, Vec<Map>) {
    let of = |want: bool| made.iter().flatten().filter(|m| m.0 == want).map(|m| m.1.clone()).collect();
    (of(true), of(false))
}

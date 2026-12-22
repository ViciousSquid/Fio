//! Small tool windows, each a page of rows beside the 3D view: Debug >
//! Project Overview... and Validate All Connections..., Tools > HD Readiness
//! Report... (the reports are `fio_app::map_reports`), Edit > Colours...,
//! and the Plugins menu's items.

use super::App;
use crate::qt::{self, ShowDialog};
use egui::{vec2, Align2, Color32, Id, Rect, Sense, Ui};
use fio_app::colours::{Colours, Rgb};
use fio_app::plugins::{self, Plugin, PLUGINS};
use fio_app::map_reports::{self as mr, Overview, Status, TextureRow, Validation};
use fio_editor::Command;
use fio_world::ObjectRef;

const ROW_H: f32 = 24.0;

pub(crate) fn sid(salt: impl std::hash::Hash + std::fmt::Debug) -> Id {
    Id::NULL.with(egui::IdSalt::new(("tool-window", salt)))
}

/// A push button as wide as its text; `strong` for a dialog's default.
pub(crate) fn button(ui: &mut Ui, text: &str, strong: bool) -> egui::Response {
    let f = if strong { qt::bold(ui) } else { qt::font(ui) };
    let (r, place) = ui.allocate_exact_size(vec2(qt::text_width(ui, text, &f) + 28.0, 28.0), Sense::hover());
    qt::button(ui, r, place.id.with(egui::IdSalt::new(text)), text, strong)
}

pub(crate) fn note(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).color(qt::p().dim)).wrap());
}

/// A report as last worked out, and the map's state then.
struct Held<T> {
    of: u64,
    report: T,
}

#[derive(Default)]
pub(crate) struct Windows {
    overview: Option<Held<(Overview, String, String)>>,
    validation: Option<Held<Validation>>,
    readiness: Option<Held<Vec<TextureRow>>>,
    colours: Option<ColoursWin>,
    /// The plugin whose About is shown.
    pub(crate) plugin: Option<&'static Plugin>,
}

struct ColoursWin {
    now: Colours,
    tab: usize,
}

fn show_plugin(ctx: &egui::Context, p: &Plugin) -> bool {
    let mut open = true;
    let mut ok = false;
    egui::Window::new(format!("{} v{}", p.name, p.version))
        .open(&mut open)
        .collapsible(false)
        .resizable(false)
        .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
        .show_dialog(ctx, |ui| {
            ui.set_width(360.0);
            ui.label(p.what);
            ui.add_space(6.0);
            note(ui, p.here);
            ui.add_space(6.0);
            ui.label(format!("Version: {}\nCategory: {}", p.version, p.category));
            note(ui, &format!("Place its entities from here or the 2D view's right-click menu under {}.", plugins::menu_path(p)));
            ui.add_space(8.0);
            ok = button(ui, "OK", true).clicked();
        });
    open && !ok && !ctx.input(|i| i.key_pressed(egui::Key::Escape))
}

fn colour_of(s: Status) -> Color32 {
    match s {
        Status::Missing => Color32::from_rgb(0xE5, 0x73, 0x73),
        Status::Runtime => Color32::from_rgb(0xFF, 0xD5, 0x4F),
        Status::Generated | Status::HandMade => Color32::from_rgb(0x81, 0xC7, 0x84),
        Status::Tool | Status::NotSurface => qt::p().dim,
    }
}

/// A list's row: hovered and clicked as one.
fn row(ui: &mut Ui, h: f32) -> (Rect, egui::Response) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    if resp.hovered() {
        ui.painter().rect_filled(r, 0.0, qt::p().field_hover);
    }
    (r, resp)
}

/// `cells` side by side in `r`, each cut at its column's end.
fn cells(ui: &Ui, r: Rect, widths: &[Option<f32>], cells: &[(&str, Color32)], strong: bool) {
    let font = if strong { qt::bold(ui) } else { qt::font(ui) };
    for (c, (text, colour)) in qt::columns(r.shrink2(vec2(8.0, 0.0)), widths, 10.0).into_iter().zip(cells) {
        let p = ui.painter().with_clip_rect(c.intersect(ui.clip_rect()));
        p.text(c.left_center(), Align2::LEFT_CENTER, *text, font.clone(), *colour);
    }
}

fn header(ui: &mut Ui, widths: &[Option<f32>], titles: &[&str]) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    ui.painter().rect_filled(r, 0.0, qt::p().field);
    let titles: Vec<(&str, Color32)> = titles.iter().map(|t| (*t, qt::p().text)).collect();
    cells(ui, r, widths, &titles, true);
}

impl App {
    /// The map's state for the reports: they are worked out when it has
    /// changed, and never from a world Play is moving.
    fn report_stale<T>(&self, held: &Option<Held<T>>) -> bool {
        !self.owner.away() && !self.playing() && held.as_ref().is_some_and(|h| h.of != self.ed.revision)
    }

    pub(crate) fn open_overview(&mut self) {
        self.whole_world();
        let report = self.overview_now();
        self.ui.windows.overview = Some(Held { of: self.ed.revision, report });
    }

    fn overview_now(&self) -> (Overview, String, String) {
        let (created, modified) = mr::timestamps(&self.ed.world, self.ed.path.as_deref());
        (Overview::of(&self.ed.world, &self.ed.registry), created, modified)
    }

    pub(crate) fn open_validation(&mut self) {
        self.whole_world();
        self.ui.windows.validation = Some(Held { of: self.ed.revision, report: mr::validate(&self.ed.world) });
    }

    pub(crate) fn open_readiness(&mut self) {
        self.whole_world();
        self.ui.windows.readiness = Some(Held { of: self.ed.revision, report: mr::readiness(&self.ed.world, &self.root) });
    }

    pub(crate) fn open_colours(&mut self) {
        if self.ui.windows.colours.is_none() {
            self.ui.windows.colours = Some(ColoursWin { now: self.ui.settings.colours, tab: 0 });
        }
    }

    /// The Plugins menu (`_build_plugins_menu`).
    pub(crate) fn plugins_menu(&mut self, ui: &mut Ui) {
        for (i, p) in PLUGINS.iter().enumerate() {
            ui.menu_button(p.name, |ui| {
                qt::menu(ui);
                let on = self.ui.settings.plugins.on(i);
                if on && !p.demos.is_empty() {
                    for d in p.demos {
                        if ui.button(d.label).on_hover_text(d.tip).clicked() {
                            self.open_demo(p, d);
                            ui.close();
                        }
                    }
                    ui.separator();
                }
                let mut ticked = on;
                if crate::ui::menu_check(ui, &mut ticked, "Enabled", "").clicked() {
                    self.switch_plugin(i, !on);
                    ui.close();
                }
                ui.separator();
                ui.add_enabled(false, egui::Button::new("Add entity (at origin):"));
                for (label, class) in p.entities {
                    let b = ui.add_enabled(on && !self.playing(), egui::Button::new(format!("   {label}")));
                    let why = if on { "Stop Play first" } else { "Tick Enabled first" };
                    if b.on_disabled_hover_text(why).clicked() {
                        self.place_at_origin(class);
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button("About…").clicked() {
                    self.ui.windows.plugin = Some(p);
                    ui.close();
                }
            });
        }
    }

    pub(crate) fn place_at_origin(&mut self, class: &str) {
        self.edit(Command::PlaceEntity { class: class.into(), view: fio_editor::ViewKind::Top, at: [0.0; 2] });
    }

    /// A plugin's bundled map, after the unsaved-changes question.
    pub(crate) fn open_demo(&mut self, p: &Plugin, d: &plugins::Demo) {
        let path = self.root.join("plugins").join(p.key).join(d.file);
        if path.is_file() {
            self.guard_unsaved(crate::ui::Pending::Open(crate::loading::Source::File(path)));
        } else {
            let said = format!("{} is missing from the {} plugin.", d.file, p.name);
            self.ui.console.toast(fio_app::console::ToastLevel::Error, said, None);
        }
    }

    /// A map has been opened: its plugins on, the last one's off.
    pub(crate) fn plugins_for_map(&mut self) {
        self.ui.settings.plugins.map_opened(&self.ed.world);
        self.plugins_to_play();
    }

    /// What Play goes by of the switches: the one that runs, or the next.
    pub(crate) fn plugins_to_play(&mut self) {
        self.sim_home();
        let on = self.ui.settings.plugins;
        self.ed.world.streaming_off = !on.on(plugins::BIG_WORLD);
        if let Some(s) = self.session.as_mut() {
            s.set_tidy(&mut self.ed.world, on.on(plugins::TIDY));
        }
    }

    /// `_toggle_plugin`.
    pub(crate) fn switch_plugin(&mut self, i: usize, on: bool) {
        self.ui.settings.plugins.set(i, on);
        self.plugins_to_play();
        let text = self.ui.settings.plugins.save(&self.ui.settings.read_text());
        if let Err(e) = self.ui.settings.write_text(&text) {
            self.ui.status = format!("Settings not saved: {e}");
        }
        let said = format!("Plugin '{}' {}", PLUGINS[i].name, if on { "enabled" } else { "disabled" });
        self.ui.console.toast(fio_app::console::ToastLevel::Info, said, None);
    }

    pub(crate) fn tool_windows(&mut self, ctx: &egui::Context) {
        if self.report_stale(&self.ui.windows.overview) {
            self.open_overview();
        }
        if self.report_stale(&self.ui.windows.validation) {
            self.open_validation();
        }
        if self.report_stale(&self.ui.windows.readiness) {
            self.open_readiness();
        }
        self.overview_window(ctx);
        self.validation_window(ctx);
        self.readiness_window(ctx);
        self.colours_window(ctx);
        if self.ui.windows.plugin.is_some_and(|p| !show_plugin(ctx, p)) {
            self.ui.windows.plugin = None;
        }
    }

    fn overview_window(&mut self, ctx: &egui::Context) {
        let Some(held) = &self.ui.windows.overview else { return };
        let (o, created, modified) = &held.report;
        let name = self.ed.path.as_ref().and_then(|p| p.file_name()).map_or("Untitled".into(), |n| n.to_string_lossy().into_owned());
        let mut open = true;
        let at = self.beside_3d(ctx, vec2(300.0, 420.0));
        egui::Window::new("Project Overview").open(&mut open).collapsible(false).resizable(false).default_pos(at).show_dialog(ctx, |ui| {
            ui.set_width(300.0);
            ui.label(egui::RichText::new(name).font(qt::bold(ui)).color(Color32::from_rgb(0xF0, 0x80, 0x00)));
            ui.add_space(4.0);
            for block in o.blocks() {
                for (label, n) in block {
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 21.0), Sense::hover());
                    qt::label(ui, r, label, qt::p().dim);
                    ui.painter().text(r.right_center(), Align2::RIGHT_CENTER, n.to_string(), qt::bold(ui), qt::p().text);
                }
                ui.add_space(8.0);
            }
            for (label, when) in [("Created:", created), ("Last modified:", modified)] {
                let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 21.0), Sense::hover());
                qt::label(ui, r, label, qt::p().dim);
                ui.painter().text(r.right_center(), Align2::RIGHT_CENTER, when, qt::font(ui), qt::p().text);
            }
        });
        if !open {
            self.ui.windows.overview = None;
        }
    }

    fn validation_window(&mut self, ctx: &egui::Context) {
        const COLS: [Option<f32>; 3] = [Some(140.0), Some(120.0), None];
        let Some(held) = &self.ui.windows.validation else { return };
        let v = &held.report;
        let mut open = true;
        let mut picked: Option<ObjectRef> = None;
        let at = self.beside_3d(ctx, vec2(620.0, 420.0));
        egui::Window::new("Validate Connections").open(&mut open).default_pos(at).default_size([620.0, 420.0]).show_dialog(ctx, |ui| {
            if v.problems.is_empty() {
                ui.label(match v.total {
                    0 => "The map has no connections.".to_string(),
                    n => format!("All {n} connection(s) are valid."),
                });
                ui.allocate_space(vec2(ui.available_width(), 0.0));
                return;
            }
            ui.label(format!("{} of {} connection(s) have problems. Click one to select its object.", v.problems.len(), v.total));
            ui.add_space(4.0);
            header(ui, &COLS, &["Object", "Output", "Problem"]);
            egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW_H, v.problems.len(), |ui, range| {
                for p in &v.problems[range] {
                    let (r, resp) = row(ui, ROW_H);
                    let q = qt::p();
                    cells(ui, r, &COLS, &[(p.name.as_str(), q.text), (p.what.as_str(), q.dim), (p.message.as_str(), q.text)], false);
                    if resp.on_hover_text(&p.message).clicked() {
                        picked = Some(p.object);
                    }
                }
            });
        });
        if !open {
            self.ui.windows.validation = None;
        }
        if let Some(o) = picked.filter(|_| !self.playing()) {
            self.edit(Command::Select(vec![o]));
        }
    }

    fn readiness_window(&mut self, ctx: &egui::Context) {
        const COLS: [Option<f32>; 3] = [None, Some(210.0), Some(110.0)];
        let Some(held) = &self.ui.windows.readiness else { return };
        let rows = &held.report;
        let mut open = true;
        let at = self.beside_3d(ctx, vec2(640.0, 480.0));
        egui::Window::new("HD Readiness Report").open(&mut open).default_pos(at).default_size([640.0, 480.0]).show_dialog(ctx, |ui| {
            ui.label(format!("This map: {}.", mr::readiness_summary(rows)));
            note(
                ui,
                "The Advanced renderer lights a surface by its material maps: <name>_n (normal), _m (metalness, \
                 roughness, occlusion) and _h (height) beside the texture.",
            );
            ui.add_space(4.0);
            header(ui, &COLS, &["Texture", "Material maps", "Used by"]);
            egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, ROW_H, rows.len(), |ui, range| {
                for (name, status, uses) in &rows[range] {
                    let (r, _) = row(ui, ROW_H);
                    let q = qt::p();
                    cells(ui, r, &COLS, &[(name, q.text), (status.label(), colour_of(*status)), (&uses.join(", "), q.dim)], false);
                }
            });
        });
        if !open {
            self.ui.windows.readiness = None;
        }
    }

    fn colours_window(&mut self, ctx: &egui::Context) {
        let at = self.beside_3d(ctx, vec2(380.0, 260.0));
        let Some(win) = &mut self.ui.windows.colours else { return };
        let mut open = true;
        let (mut ok, mut cancel) = (false, false);
        egui::Window::new("Colours").open(&mut open).collapsible(false).resizable(false).default_pos(at).show_dialog(ctx, |ui| {
            ui.set_width(380.0);
            let h = qt::tab_bar(ui, ui.cursor().min, sid("colours-tabs"), &["Grid", "Windows"], &mut win.tab);
            ui.allocate_exact_size(vec2(380.0, h + 8.0), Sense::hover());
            let d = Colours::default();
            let c = &mut win.now;
            if win.tab == 0 {
                colour_row(ui, "Major colour:", &mut c.major);
                colour_row(ui, "Minor colour:", &mut c.minor);
                colour_row(ui, "Background:", &mut c.background);
                if button(ui, "Defaults", false).clicked() {
                    (c.major, c.minor, c.background) = (d.major, d.minor, d.background);
                }
            } else {
                note(ui, "The pause menu and the other windows floating in the 3D view.");
                colour_row(ui, "Title bar:", &mut c.header);
                if button(ui, "Defaults", false).clicked() {
                    c.header = d.header;
                }
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ok = button(ui, "OK", true).clicked();
                cancel = button(ui, "Cancel", false).clicked();
            });
        });
        cancel |= ctx.input(|i| i.key_pressed(egui::Key::Escape));
        if ok {
            let now = win.now;
            let text = self.ui.settings.read_text();
            self.ui.status = match self.ui.settings.write_text(&now.to_ini(&text)) {
                Ok(()) => {
                    self.ui.settings.colours = now;
                    "Colours updated".into()
                }
                Err(e) => format!("Colours not saved: {e}"),
            };
        }
        if ok || cancel || !open {
            self.ui.windows.colours = None;
        }
    }
}

fn colour_row(ui: &mut Ui, label: &str, c: &mut Rgb) {
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(200.0, 32.0), Sense::hover());
        qt::label(ui, r, label, qt::p().text);
        ui.spacing_mut().interact_size = vec2(32.0, 32.0);
        egui::color_picker::color_edit_button_srgb(ui, c).on_hover_text(fio_app::colours::hex(*c));
    });
}

//! Debug > Debug Tables: Python's instrument (`tools/debug_tables.py`) on
//! Rust's tables, and its Export (`fio-debug-tables-v1`).
//!
//! Tabs as Python's: PIPELINE (Python's sections, then Rust's own GPU pools
//! and work counters), RENDERTABLE, ENTITYTABLE, MONSTERTABLE,
//! TERRAINTABLE, SOMA, GRAVITY, PORTALS (each a column picker over its
//! rows, the followed selection's row highlighted; a table Rust does not
//! have, or that is absent on this map, says so), KEY MICROSCOPE, MEMORY,
//! SELECTION. The copy ([`fio_sim::debug_tables::Snapshot`]) is taken only
//! while the window is open, at most four times a second (Python's
//! 250 ms timer), and only while the World is home: nothing is added to
//! the tick or to a frame with the window shut.

use std::path::Path;
use std::time::{Duration, Instant};

use egui::{Color32, RichText};
use fio_sim::debug_tables::{fmt_cell, Extras, Snapshot};
use fio_sim::publish::Frame;

use crate::qt::ShowDialog;
use crate::App;

const TABS: [(&str, Option<&str>); 11] = [
    ("PIPELINE", None),
    ("RENDERTABLE", Some("RenderTable")),
    ("ENTITYTABLE", Some("EntityTable")),
    ("MONSTERTABLE", Some("MonsterTable")),
    ("TERRAINTABLE", Some("TerrainTable")),
    ("SOMA", Some("SomaRows")),
    ("GRAVITY", Some("GravityVolumes")),
    ("PORTALS", Some("PortalSight")),
    ("KEY MICROSCOPE", None),
    ("MEMORY", None),
    ("SELECTION", None),
];

/// Rows drawn per table page.
const PAGE: usize = 200;

/// The window's state: the publication it copies from (kept, so a refresh
/// re-resolves only the rows that changed), the last copy, and the view.
pub(crate) struct DebugTablesUi {
    frame: Frame,
    snap: Option<Snapshot>,
    copied: Option<Instant>,
    tab: usize,
    /// The column shown per table tab.
    field: [String; TABS.len()],
    first_row: usize,
    /// The followed row last scrolled to (scrolled to once, as Python's
    /// `set_highlight`, so the rows stay free to scroll).
    scrolled: Option<(&'static str, usize)>,
    pub(crate) follow: bool,
    status: String,
}

impl Default for DebugTablesUi {
    fn default() -> Self {
        DebugTablesUi {
            frame: Frame::default(),
            snap: None,
            copied: None,
            tab: 0,
            field: Default::default(),
            first_row: 0,
            scrolled: None,
            follow: true,
            status: String::new(),
        }
    }
}

impl App {
    /// Copy the tables now (`refresh()`): publish the World as it stands
    /// into the window's own frame and take the snapshot. `None` while the
    /// World is away on the owner thread.
    pub(crate) fn debug_tables_copy(&mut self) -> Option<&Snapshot> {
        if self.owner.away() {
            return self.ui.tables.snap.as_ref();
        }
        let dt = &mut self.ui.tables;
        fio_sim::session::PlaySession::publish(
            &self.ed.world,
            self.session.as_ref(),
            &mut dt.frame,
        );
        let mut snap = Snapshot::capture(&self.ed.world, self.session.as_ref(), &dt.frame);
        snap.tables.extend(fio_sim::debug_tables::terrain_table(
            &self.scene.terrain.ground,
        ));
        snap.select(crate::followed_id(&self.ed));
        let dt = &mut self.ui.tables;
        dt.snap = Some(snap);
        dt.copied = Some(Instant::now());
        dt.snap.as_ref()
    }

    /// What the app adds to the snapshot: the renderer, the timings, the
    /// GPU pools and work counters.
    /// `drawn`: the last frame's figures, if they are known.
    pub(crate) fn debug_tables_extras(&self, drawn: Option<fio_app::drawn::Drawn>) -> Extras {
        let mut lines: Vec<String> = self
            .scene
            .stats()
            .into_iter()
            .map(|(name, n, b, r)| {
                format!("pool {name:<24} elements {n:>10}  bytes {b:>12}  retired {r:>8}")
            })
            .collect();
        lines.extend([
            format!(
                "scene generation                  {}",
                self.scene.generation
            ),
            format!(
                "objects filtered out              {}",
                self.scene.filtered.len()
            ),
            format!(
                "objects re-derived (last / total) {} / {}",
                self.scene.rebuilt_last, self.scene.rebuilt_total
            ),
            format!("bytes uploaded (last frame)       {}", self.ui.uploaded),
            format!("views rendered (last frame)       {}", self.ui.views_drawn),
            format!(
                "bounds index refreshes            {} / {}",
                self.ed.bounds.refreshed_last, self.ed.bounds.refreshed_total
            ),
            format!(
                "undo / redo steps                 {} / {}",
                self.ed.history.undo_len(),
                self.ed.history.redo_len()
            ),
        ]);
        Extras {
            renderer: format!("{}, {} lighting", self.quality_name(), self.lighting.name()),
            draw_calls: drawn.map(|d| d.draws.into()),
            visible_triangles: drawn.map(|d| d.tris),
            timings: vec![
                ("tick".into(), self.ui.sim_ms),
                ("paint".into(), self.ui.render_ms),
                ("frame".into(), self.ui.frame_ms),
            ],
            pipeline_lines: lines,
        }
    }

    /// Export, the file chosen.
    pub(crate) fn debug_tables_to(&mut self, path: &Path) {
        self.ui.tables.status = match self.export_debug_tables(path) {
            Ok(n) => format!("EXPORT {} ({n} bytes)", path.display()),
            Err(e) => format!("EXPORT FAILED — {e}"),
        };
    }

    /// Export: copy the tables now and write the archive to `path`.
    pub(crate) fn export_debug_tables(&mut self, path: &Path) -> Result<usize, String> {
        self.whole_world();
        self.debug_tables_copy();
        let snap = self.ui.tables.snap.clone().ok_or("no tables copied")?;
        // The views as they were drawn last, drawn once more to be counted.
        let (views, chunks) = (
            self.last_views.clone(),
            self.scene.pools.brush_chunks.clone(),
        );
        let drawn = self.gfx_home().and_then(|g| g.figures_now(&views, &chunks));
        let extras = self.debug_tables_extras(drawn.map(|f| f.drawn));
        let bytes = fio_sim::debug_tables::export_zip(&snap, &extras)?;
        std::fs::write(path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(bytes.len())
    }

    /// The window (Debug > Debug Tables).
    pub(crate) fn debug_tables_window(&mut self, ctx: &egui::Context) {
        let stale = self
            .ui
            .tables
            .copied
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(250));
        if stale {
            self.debug_tables_copy();
        }
        // Keep refreshing while open (Python's timer).
        ctx.request_repaint_after(Duration::from_millis(250));
        let extras = self.debug_tables_extras(self.sysmon.monitor.shown().map(|c| c.drawn));
        let mut open = true;
        let mut export = false;
        let at = self.beside_3d(ctx, egui::vec2(900.0, 560.0));
        egui::Window::new("Fio — Debug Tables")
            .open(&mut open)
            .default_pos(at)
            .default_width(900.0)
            .default_height(560.0)
            .show_dialog(ctx, |ui| {
                let dt = &mut self.ui.tables;
                ui.horizontal(|ui| {
                    ui.label("DENSE NUMERICAL INSTRUMENT");
                    ui.label(RichText::new(extras.renderer.to_uppercase()).color(Color32::from_rgb(0xf0, 0x80, 0)).strong());
                    ui.checkbox(&mut dt.follow, "FOLLOW SELECTION");
                    if ui.button("Refresh").clicked() {
                        dt.copied = None;
                    }
                    if ui.button("Export...").on_hover_text("Export the complete numerical snapshot for later analysis").clicked() {
                        export = true;
                    }
                });
                let Some(snap) = dt.snap.as_ref() else {
                    ui.label("DETACHED — waiting for the World");
                    return;
                };
                let chain = if dt.follow { snap.follow_chain() } else { String::new() };
                ui.monospace(format!("ATTACHED  |  {}{}", chain, if dt.status.is_empty() { String::new() } else { format!("  |  {}", dt.status) }));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().interact_size.y = crate::qt::tab_height(ui);
                    for (i, (name, _)) in TABS.iter().enumerate() {
                        if ui.selectable_label(dt.tab == i, *name).clicked() && dt.tab != i {
                            dt.tab = i;
                            dt.first_row = 0;
                        }
                    }
                });
                ui.separator();
                let text = |ui: &mut egui::Ui, s: String| {
                    egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
                        ui.monospace(s);
                    });
                };
                match TABS[dt.tab] {
                    ("PIPELINE", _) => text(ui, snap.pipeline_text(&extras)),
                    ("KEY MICROSCOPE", _) => text(
                        ui,
                        "NO VISIBLE RENDERTABLE SLOTS\n\nRust batches brush draws per texture on the GPU \
                         (chunk culling, multi-draw); it keeps no per-brush texture-name ids or \
                         logical render keys to show."
                            .into(),
                    ),
                    ("MEMORY", _) => text(ui, snap.memory_text()),
                    ("SELECTION", _) => text(ui, snap.selection_dump()),
                    (_, Some(label)) => table_view(ui, snap, label, &mut dt.field[dt.tab], &mut dt.first_row, &mut dt.scrolled, dt.follow),
                    _ => {}
                }
            });
        if export {
            self.ask_debug_tables();
        }
        self.ui.show_tables = open;
    }
}

/// One table tab: a column picker and the rows of that column.
fn table_view(
    ui: &mut egui::Ui,
    snap: &Snapshot,
    label: &'static str,
    field: &mut String,
    first: &mut usize,
    scrolled: &mut Option<(&'static str, usize)>,
    follow: bool,
) {
    let Some(t) = snap.table(label) else {
        let why = match label {
            "TerrainTable" => "No terrain on this map.",
            "MonsterTable" => "No MonsterTable.",
            "SomaRows" => "No physics bodies (or not in Play) — absent.",
            "GravityVolumes" => "No gravity volumes (or not in Play) — absent.",
            "PortalSight" => "No portals (or not in Play) — absent.",
            _ => "Absent.",
        };
        ui.label(why);
        return;
    };
    if t.fields.iter().all(|(n, _)| n != field) {
        *field = t.fields.first().map(|(n, _)| n.clone()).unwrap_or_default();
    }
    let highlight = if follow {
        snap.followed_rows()
            .ok()
            .and_then(|(_, rows)| rows.into_iter().find(|(l, _)| *l == label).map(|(_, r)| r))
    } else {
        None
    };
    ui.horizontal(|ui| {
        ui.label(label);
        egui::ComboBox::from_id_salt(("dt-field", label))
            .selected_text(field.as_str())
            .show_ui(ui, |ui| {
                for (n, _) in &t.fields {
                    ui.selectable_value(field, n.clone(), n);
                }
            });
        if let Some(a) = t.field(field) {
            let shown: Vec<usize> = a
                .shape
                .iter()
                .enumerate()
                .map(|(i, &d)| if i == 0 { d.min(t.count) } else { d })
                .collect();
            ui.monospace(format!(
                "shape={shown:?}  dtype={}  bytes={}",
                a.dtype,
                fio_sim::debug_tables::commas(a.nbytes() as u64)
            ));
        }
    });
    let Some(a) = t.field(field) else { return };
    let rows = t.count.min(a.rows());
    if let Some(h) = highlight {
        if h < *first || h >= *first + PAGE {
            *first = h - h % PAGE;
        }
    }
    *first = (*first).min(rows.saturating_sub(1) / PAGE * PAGE);
    ui.horizontal(|ui| {
        if ui.button("<").clicked() {
            *first = first.saturating_sub(PAGE);
        }
        ui.label(format!(
            "rows {}–{} of {rows}",
            *first,
            (*first + PAGE).min(rows).saturating_sub(1)
        ));
        if ui.button(">").clicked() && *first + PAGE < rows {
            *first += PAGE;
        }
    });
    let w = a.row_len();
    egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
        egui::Grid::new(("dt-grid", label))
            .striped(true)
            .show(ui, |ui| {
                ui.strong("");
                for k in 0..w {
                    ui.strong(if w == 1 {
                        field.clone()
                    } else {
                        format!("{field}[{k}]")
                    });
                }
                ui.end_row();
                for r in *first..(*first + PAGE).min(rows) {
                    let hot = highlight == Some(r);
                    let cell = |s: String| {
                        if hot {
                            RichText::new(s)
                                .monospace()
                                .background_color(Color32::from_rgb(0xf0, 0x80, 0))
                                .color(Color32::from_rgb(0x10, 0x12, 0x14))
                        } else {
                            RichText::new(s).monospace()
                        }
                    };
                    let head = ui.label(cell(r.to_string()));
                    if hot && *scrolled != Some((label, r)) {
                        *scrolled = Some((label, r));
                        head.scroll_to_me(Some(egui::Align::Center));
                    }
                    for k in 0..w {
                        ui.label(cell(fmt_cell(a, r * w + k)));
                    }
                    ui.end_row();
                }
            });
    });
}

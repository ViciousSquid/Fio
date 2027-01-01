//! Tools > Export Game Package... and Play Game Package...
//! (`editor/package_dialog.py`, `package_exporter.py`, `export_job.py`,
//! `main_window.play_package_from_path`).
//!
//! An export reads files only, on a worker; the map being edited is written
//! to a folder of its own first, so it is packed as it is now. A package is
//! played where it is: nothing of it is extracted.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;

use egui::{vec2, Color32, RichText};
use fio_app::console::ToastLevel;
use fio_app::game_code::Home;
use fio_format::asset_archive;
use fio_format::package_export::{self, Exported, Hooks, OwnGame, Progress};
use fio_format::package_session::PackageSession;
use fio_json::{Map, Value};

use crate::kiosk::Way;
use crate::loading::{Source, Then};
use crate::qt::ShowDialog;
use crate::App;

struct Job {
    rx: Receiver<Result<Exported, String>>,
    progress: Arc<Progress>,
    output: PathBuf,
}

/// The export window.
#[derive(Default)]
pub(crate) struct ExportUi {
    pub open: bool,
    /// Just opened: the title is what is typed first.
    fresh: bool,
    title: String,
    author: String,
    version: String,
    description: String,
    /// How the last export went.
    said: Option<(ToastLevel, String)>,
    job: Option<Job>,
}

impl ExportUi {
    #[cfg(test)]
    pub(crate) fn exporting(&self) -> bool {
        self.job.is_some()
    }
}

fn file_name(p: &Path) -> String {
    p.file_name().unwrap_or_default().to_string_lossy().into()
}

impl App {
    pub(crate) fn open_export(&mut self) {
        let e = &mut self.ui.export;
        e.open = true;
        e.fresh = true;
        if e.version.is_empty() {
            e.version = "1.0.0".into();
        }
        if e.job.is_none() {
            e.said = None;
        }
    }

    pub(crate) fn export_window(&mut self, ctx: &egui::Context) {
        self.poll_export(ctx);
        if !self.ui.export.open {
            return;
        }
        let (mut open, mut export, mut stop) = (true, false, false);
        let at = self.beside_3d(ctx, vec2(420.0, 400.0));
        let base = self.ed.path.as_deref().map_or("untitled".into(), file_name);
        let code = self.export_code_line();
        let e = &mut self.ui.export;
        egui::Window::new("Export Game Package").open(&mut open).collapsible(false).resizable(false).default_pos(at).show_dialog(ctx, |ui| {
            ui.set_width(400.0);
            ui.weak(format!("Base map: {base}"));
            if let Some(code) = &code {
                ui.weak(code);
            }
            ui.add_space(4.0);
            egui::Grid::new("export-form").num_columns(2).spacing([10.0, 8.0]).show(ui, |ui| {
                for (name, text, hint) in [
                    ("Package Title:", &mut e.title, "Required"),
                    ("Author:", &mut e.author, ""),
                    ("Version:", &mut e.version, ""),
                ] {
                    ui.label(name);
                    let field = ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(280.0));
                    if std::mem::take(&mut e.fresh) {
                        field.request_focus();
                    }
                    ui.end_row();
                }
                ui.label("Description:");
                ui.add(egui::TextEdit::multiline(&mut e.description).desired_rows(4).desired_width(280.0));
                ui.end_row();
            });
            if let Some(job) = &e.job {
                let (done, of) = (job.progress.done.load(Relaxed), job.progress.of.load(Relaxed));
                ui.label(format!("Exporting {}...", file_name(&job.output)));
                let bar = egui::ProgressBar::new(if of == 0 { 0.0 } else { done as f32 / of as f32 });
                ui.add(if of == 0 { bar } else { bar.text(format!("{done} of {of} files")) });
            } else if let Some((level, text)) = &e.said {
                let colour = match level {
                    ToastLevel::Success => Color32::from_rgb(0x4c, 0xaf, 0x50),
                    ToastLevel::Warning => Color32::from_rgb(0xff, 0xb3, 0x00),
                    _ => Color32::from_rgb(0xf4, 0x43, 0x36),
                };
                egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                    ui.add(egui::Label::new(RichText::new(text).color(colour)).wrap());
                });
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let ready = e.job.is_none() && !e.title.trim().is_empty();
                export = ui.add_enabled(ready, egui::Button::new("Export...")).on_disabled_hover_text("Give the package a title first").clicked();
                stop = e.job.is_some() && ui.button("Stop").clicked();
            });
        });
        if stop {
            if let Some(job) = &e.job {
                job.progress.cancel.store(true, Relaxed);
            }
        }
        e.open = open;
        if export {
            let title = e.title.trim().to_string();
            self.ask_export(&title);
        }
    }

    /// `_run_export`: the file is chosen.
    pub(crate) fn export_package(&mut self, output: PathBuf) {
        if self.ui.export.job.is_some() {
            return self.say(ToastLevel::Error, "A package export is already running".into());
        }
        self.sim_home();
        let copy = match self.map_for_export() {
            Ok(map) => map,
            Err(e) => return self.say(ToastLevel::Error, format!("Failed to snapshot the map for export: {e}")),
        };
        let home = self.game_home();
        let e = &mut self.ui.export;
        let mut metadata = Map::new();
        for (key, text) in [("title", &e.title), ("author", &e.author), ("version", &e.version), ("description", &e.description)] {
            metadata.insert(key, Value::Str(text.trim().into()));
        }
        let progress = Arc::new(Progress::default());
        let (tx, rx) = channel();
        let (root, at, p) = (self.root.clone(), output.clone(), progress.clone());
        let beside = self.ed.path.as_deref().filter(|p| !fio_app::user_paths::inside(p, &root)).and_then(Path::parent);
        let own: Vec<PathBuf> = beside.map(Path::to_path_buf).into_iter().chain([fio_app::user_paths::user_maps_dir()]).collect();
        let ctx = self.egui_ctx.clone();
        // What would not run is not packed. (Turned off, nothing of it runs.)
        let cache = self.ui.settings.prefs.run_game_code.then(|| self.game_code.cache.clone());
        let spawned = std::thread::Builder::new().name("fio-export".into()).spawn(move || {
            let game = home.map_or(Ok(None), |home| {
                let Some(code) = home.read()? else { return Ok(None) };
                if let Some(cache) = cache {
                    cache.check(&home).map_err(|e| format!("The game's own code would not run: {e}"))?;
                }
                Ok(Some(OwnGame { code, data: home.data()? }))
            });
            let _ = tx.send(game.and_then(|game| export(&root, &at, &metadata, &copy.map, &own, &p, game.as_ref())));
            drop(copy);
            ctx.request_repaint();
        });
        match spawned {
            Ok(_) => {
                e.said = None;
                e.job = Some(Job { rx, progress, output });
            }
            Err(e) => self.say(ToastLevel::Error, format!("Package export failed: {e}")),
        }
    }

    /// The open map as a file: its own when that is what is open, else a
    /// copy made now, under the map's name.
    fn map_for_export(&mut self) -> Result<Snapshot, String> {
        if let Some(path) = self.ed.path.clone().filter(|p| !self.ed.is_modified() && fio_format::pack_maps::is_file(p)) {
            return Ok(Snapshot { map: path, folder: None });
        }
        self.write_view_filters();
        let name = self.ed.path.as_deref().map_or("untitled.json".into(), file_name);
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_nanos());
        let folder = std::env::temp_dir().join(format!("fio-export-{}-{stamp}", std::process::id()));
        std::fs::create_dir(&folder).map_err(|e| e.to_string())?;
        let copy = Snapshot { map: folder.join(name), folder: Some(folder) };
        let (text, paint) = self.ed.map_text(self.ed.minified).map_err(|e| e.to_string())?;
        fio_format::fileio::commit_map_texts(&copy.map, &text, paint.as_ref()).map_err(|e| e.to_string())?;
        Ok(copy)
    }

    /// Take in the export that is done.
    pub(crate) fn poll_export(&mut self, ctx: &egui::Context) {
        let Some(job) = &self.ui.export.job else { return };
        let result = match job.rx.try_recv() {
            Ok(r) => r,
            Err(TryRecvError::Disconnected) => Err("the export stopped".into()),
            Err(TryRecvError::Empty) => return ctx.request_repaint_after(std::time::Duration::from_millis(100)),
        };
        let name = file_name(&job.output);
        let size = std::fs::metadata(&job.output).map_or(0, |m| m.len());
        self.ui.export.job = None;
        self.let_go_of_code();
        let (level, toast, said) = match result {
            Ok(done) if done.warnings.is_empty() => {
                let size = if size < 1 << 20 { format!("{} KB", size.div_ceil(1 << 10)) } else { format!("{:.1} MB", size as f64 / f64::from(1 << 20)) };
                let code = match done.data {
                    0 if done.code => ", its own code".to_string(),
                    0 => String::new(),
                    n => format!(", its own code and {n} file(s) for it"),
                };
                let what = format!("{} world(s), {} asset(s) of yours{code}, {size}", done.maps, done.assets);
                (ToastLevel::Success, format!("Package exported: {name}"), format!("Export successful!\nSaved to: {name}\n{what}"))
            }
            Ok(done) => {
                // Something was left out: every line is in the console.
                let n = done.warnings.len();
                self.ui.console.group("Warning", format!("Package {name}: {n} warning(s)"), done.warnings.clone());
                let first = done.warnings.iter().take(5).cloned().collect::<Vec<_>>().join("\n");
                let toast = format!("Package exported with {n} warning(s): {name}");
                (ToastLevel::Warning, toast, format!("Exported with {n} warning(s) to {name}:\n{first}"))
            }
            Err(e) => (ToastLevel::Error, format!("Package export failed: {e}"), format!("Export failed:\n{e}")),
        };
        self.say(level, toast);
        self.ui.export.said = Some((level, said));
        self.ui.assets.maps_changed();
    }

    // -- playing one ---------------------------------------------------------

    /// `play_package_from_path`, unsaved changes settled.
    pub(crate) fn play_package(&mut self, path: &Path) {
        match PackageSession::open(path) {
            Ok(session) => {
                if !session.required_plugins.is_empty() {
                    let names = session.required_plugins.join(", ");
                    self.ui.console.log("Info", format!("This package asks for the plugins: {names}"));
                }
                if session.version > asset_archive::CODE_VERSION {
                    let v = session.version;
                    self.ui.console.log("Warning", format!("This package is from a newer Fio (.fiopak version {v}): what this one does not know is left out"));
                }
                let start = session.start_map.clone();
                self.load(Source::Package(Arc::new(session), start), Then::Package);
            }
            Err(e) => {
                let text = format!("Failed to load game package: {e}");
                self.ui.console.log("Error", text.clone());
                self.say(ToastLevel::Error, text);
            }
        }
    }

    /// The package's first map is open: into it, as the game alone, unless
    /// `[Kiosk] launch_in_editor`.
    pub(crate) fn start_package(&mut self) {
        let Some(name) = self.package.as_ref().map(|p| file_name(&p.path)) else { return };
        let way = self.kiosk.way.take();
        let edit = match way {
            Some(Way::Play) => false,
            Some(Way::Edit) => true,
            Some(Way::AsSet) | None => self.packages_open_in_editor(),
        };
        if edit || self.window.is_none() {
            self.say(ToastLevel::Success, format!("Loaded package: {name}"));
        } else {
            self.enter_kiosk();
            self.curtain_down();
            self.kiosk.alone = way.is_some();
        }
        self.tell_package_code();
    }

    /// Settings' "Launch packages in editor mode".
    pub(crate) fn packages_open_in_editor(&self) -> bool {
        let ini = fio_app::settings::read_ini(&self.ui.settings.path);
        let set = fio_app::settings::get_ini(&ini, "Kiosk", "launch_in_editor");
        set.is_some_and(|v| matches!(v.trim().to_lowercase().as_str(), "true" | "yes" | "on" | "1"))
    }

    /// The package a map just read belongs to is the one played; a map from
    /// the disk ends it.
    pub(crate) fn settle_package(&mut self, source: &Source) {
        if !matches!((&self.own_match.code, source), (Some(Home::Package(a)), Source::Package(b, _) | Source::Guest(b, _)) if Arc::ptr_eq(a, b)) {
            self.own_match.code = None;
        }
        self.saves.world = match source {
            Source::Package(_, member) => Some(member.clone()),
            Source::Guest(_, g) => Some(g.world()),
            Source::File(_) => None,
        };
        self.saves.guest = match source {
            Source::Guest(_, g) => Some(g.clone()),
            _ => None,
        };
        self.set_package(match source {
            Source::Package(p, _) | Source::Guest(p, _) => Some(p.clone()),
            Source::File(_) => None,
        });
    }

    /// `set_package`, `_close_package`: serve `package`'s assets after the
    /// project's own, or end it. What either package gave under a name is
    /// read again.
    pub(crate) fn set_package(&mut self, package: Option<Arc<PackageSession>>) {
        let same = match (&self.package, &package) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        let old = std::mem::replace(&mut self.package, package);
        asset_archive::set_package(&self.root, self.package.as_ref().map(|p| p.path.as_path()));
        let names: std::collections::HashSet<String> =
            [&old, &self.package].into_iter().flatten().flat_map(|p| p.names.iter()).map(|n| asset_archive::casefold(n)).collect();
        let theirs = |path: &str| names.contains(&asset_archive::casefold(path));
        if let Some(t) = self.scene.textures.as_mut() {
            t.forget(theirs);
        }
        if let Some(m) = self.scene.models.as_mut() {
            m.cache.forget(theirs);
        }
        if let Some(p) = &self.package {
            // Fio's own files are not in it: say when they differ here.
            let mut assets = fio_sim::assets::Assets::new(&self.root);
            let odd = p.unlike(|n| assets.bytes(n));
            let list = |known: bool| odd.iter().filter(|(_, k)| *k == known).map(|(n, _)| n.as_str()).collect::<Vec<_>>();
            for (names, why) in [(list(false), "come with another version of Fio; updating Fio may help"), (list(true), "are changed or missing in this Fio")] {
                if !names.is_empty() {
                    let some = names.iter().take(8).copied().collect::<Vec<_>>().join(", ");
                    let text = format!("The world may look different here: {} of the files it uses {why}: {some}", names.len());
                    self.ui.console.log("Warning", text);
                }
            }
        }
        let own = |n: &str| [&old, &self.package].into_iter().flatten().any(|p| p.own.contains(&asset_archive::casefold(n)));
        self.audio.view.library.forget_level(own);
        let ctx = self.egui_ctx.clone();
        self.ui.assets.archives_changed(&ctx, &self.root);
    }
}

/// A map to export; the copy's folder goes with it.
struct Snapshot {
    map: PathBuf,
    folder: Option<PathBuf>,
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        if let Some(f) = &self.folder {
            let _ = std::fs::remove_dir_all(f);
        }
    }
}

/// The exporter with the rules of the crates it does not know.
pub(crate) fn export(root: &Path, output: &Path, metadata: &Map, map: &Path, own_maps: &[PathBuf], progress: &Progress, game: Option<&OwnGame>) -> Result<Exported, String> {
    let fonts = fio_sim::decal_text::other_fonts(root);
    let hooks = Hooks {
        own_maps,
        font_file: &|name| fio_sim::decal_text::font_file(name, &fonts),
    };
    package_export::export_with(root, output, metadata, map, &hooks, progress, game)
}

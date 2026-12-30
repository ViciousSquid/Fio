//! Opening a map: read on a worker while the window goes on drawing, with
//! the panel that says so (`editor/loading_overlay.py`,
//! `main_window._load_level`), and what follows once it is read.
//!
//! The open map stays as it is until the new one is whole: a file that is
//! not a map, or a level Play cannot go to, changes nothing. Meanwhile the
//! window takes no input (an edit would be lost) and Play stands still.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{pos2, vec2, Color32, FontId, Rect, Stroke, StrokeKind};
use fio_app::console::ToastLevel;
use fio_editor::Editor;
use fio_format::package_session::PackageSession;

use crate::guest_map::Guest;
use crate::net_same::Go;
use crate::savegame_ui::ReadSave;
use crate::App;

/// Where a map is read from.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Source {
    File(PathBuf),
    /// A map in a game package.
    Package(Arc<PackageSession>, String),
    /// A person's own map, played in a package's game.
    Guest(Arc<PackageSession>, Guest),
}

impl Source {
    pub(crate) fn there(&self) -> bool {
        match self {
            Source::File(p) => fio_format::pack_maps::is_file(p),
            Source::Package(..) => true,
            Source::Guest(_, g) => g.of_the_editor() || fio_format::pack_maps::is_file(&g.map),
        }
    }

    /// Its file's name.
    pub(crate) fn name(&self) -> String {
        match self {
            Source::File(p) => p.file_name().unwrap_or_default().to_string_lossy().into(),
            Source::Package(_, member) => member.rsplit('/').next().unwrap_or(member).into(),
            Source::Guest(_, g) => g.name().into(),
        }
    }
}

/// What it is opened for.
pub(crate) enum Then {
    Open,
    /// A save made on it is played.
    Save(ReadSave),
    /// A game package's first map: it is played.
    Package,
    /// The editor's map, for a match in a package's game (`play_with.rs`).
    Match,
    /// A match on several machines, for all of them (`net_play.rs`).
    Shared,
    /// A level change (`App::change_level`).
    Level {
        spawn: String,
        from_game: bool,
    },
}

type Read = Result<Editor, String>;

pub(crate) struct Loading {
    name: String,
    stage: Arc<Mutex<String>>,
    since: Instant,
    rx: Receiver<Read>,
    read: Option<Read>,
    what: Option<(Source, Then)>,
}

/// A map read sooner than this shows no panel: it would only flash.
const PATIENCE: Duration = Duration::from_millis(150);
/// What is still loading after this is not waited for.
pub(crate) const LONGEST: Duration = Duration::from_secs(60);
/// Between two pictures of the panel.
const BEAT: Duration = Duration::from_millis(33);

/// The map's level where it is not read from `source` itself.
enum Level {
    /// The editor's: what `source` has besides goes into it.
    Editors(fio_json::Value),
    /// All there is of it.
    Whole(fio_json::Value),
}

fn read(source: &Source, level: Option<Level>, root: &Path, say: impl Fn(String)) -> Read {
    let ed = match level {
        Some(Level::Whole(level)) => {
            say(format!("Reading {}", source.name()));
            let registry = fio_editor::default_registry(Some(root));
            let now = fio_editor::editor::now_iso;
            Editor::load_doc_owned(level, registry, crate::new_context(), now).map_err(|e| said(&e))?
        }
        Some(Level::Editors(level)) => read_map(source, Some(level), root, &say)?,
        None => read_map(source, None, root, &say)?,
    };
    // The models' GUI screens, which mean reading the models: of a Big World
    // map those round the start, where it will be seen from.
    let things = &ed.world.things;
    let near = fio_sim::streaming::resident_rows(&ed.world, &fio_geometry::GeoCache::new());
    let rows = near.map_or_else(|| (0..things.len()).collect(), |(_, rows)| rows);
    let props = || {
        rows.iter()
            .map(|&r| &things.props[r])
            .filter(|p| p.contains_key("model_path"))
    };
    if props().next().is_some() {
        say(format!("Reading the screens of {} models", props().count()));
    }
    fio_sim::gui_models::warm(root, props().map(fio_sim::gui_models::model_path_of));
    Ok(ed)
}

/// Read the GUI screens of the models `props` name, on a thread of its own.
pub(crate) fn warm_screens<'a>(
    root: &Path,
    props: impl Iterator<Item = &'a fio_json::Map>,
) -> Option<std::thread::JoinHandle<()>> {
    let props = props.filter(|p| p.contains_key("model_path"));
    let models: std::collections::BTreeSet<String> =
        props.map(fio_sim::gui_models::model_path_of).collect();
    let root = root.to_path_buf();
    let read = move || fio_par::background(|| fio_sim::gui_models::warm(&root, models));
    std::thread::Builder::new()
        .name("fio-screens".into())
        .spawn(read)
        .ok()
}

/// `level`: the editor's map, for a source that is that.
fn read_map(source: &Source, level: Option<fio_json::Value>, root: &Path, say: &impl Fn(String)) -> Read {
    let registry = fio_editor::default_registry(Some(root));
    let cx = crate::new_context();
    let file = match source {
        Source::File(p) => Some(p),
        Source::Guest(_, g) if !g.of_the_editor() => Some(&g.map),
        _ => None,
    };
    let size = match file {
        Some(p) => fio_format::pack_maps::size_and_time(p)
            .map_or(String::new(), |(len, _)| {
                format!(" ({} KB)", len.div_ceil(1024))
            }),
        None => String::new(),
    };
    say(format!("Reading {}{size}", source.name()));
    match source {
        Source::File(path) => Editor::open_staged(path, registry, cx, || {
            say("Placing its brushes and things".into())
        })
        .map_err(|e| said(&e)),
        Source::Package(session, member) => {
            let (mut level, note) = session.load_map(member)?;
            say("Placing its brushes and things".into());
            let ids = fio_editor::ids::mend(&mut level);
            let now = fio_editor::editor::now_iso;
            let mut ed = Editor::load_doc_owned(fio_json::Value::Object(level), registry, cx, now)
                .map_err(|e| said(&e))?;
            ed.load_errors.extend(note);
            ed.take_mended(Some(ids));
            Ok(ed)
        }
        Source::Guest(package, g) => g.read(package, level, root, |s| say(s.into())),
    }
}

/// How much there is of what was read.
fn ed_counts(read: Option<&Read>) -> String {
    match read {
        Some(Ok(ed)) => format!(
            "{} brushes and {} things",
            ed.world.brushes.len(),
            ed.world.things.len()
        ),
        _ => "the map".into(),
    }
}

/// An error as it is told.
pub(crate) fn said(e: &fio_editor::EditorError) -> String {
    match e {
        fio_editor::EditorError::Io(s) | fio_editor::EditorError::Load(s) => s.clone(),
        e => format!("{e:?}"),
    }
}

impl App {
    /// Whether what a map shows is loaded first and the rest once it is on
    /// the screen: not where nobody looks (a test, a script), which has
    /// everything at once, in one order.
    pub(crate) fn waits_for_loads(&self) -> bool {
        (self.window.is_some() || self.splash.is_some()) && self.opts.max_frames.is_none()
    }

    /// The map just opened, seen from the camera: a Big World map streamed
    /// round it, and what it shows asked for.
    pub(crate) fn show_first(&mut self) {
        let eye = self.cam.pos.map(f64::from);
        fio_sim::model_cache::want(&fio_sim::model_cache::Want::of_world(&self.ed.world));
        self.editor_stream
            .frame(&mut self.ed.world, &fio_geometry::GeoCache::new(), eye);
        self.scene.set_editing(true);
        self.scene.ask(&self.ed.world, eye);
    }

    /// A map opened before there is a window (Fio was given it) is waited for
    /// on the splash.
    pub(crate) fn wait_behind_splash(&mut self) {
        if let Some(s) = self.splash.as_mut().filter(|_| self.window.is_none()) {
            let eye = self.cam.pos.map(f64::from);
            self.scene
                .wait_for_loads(&self.ed.world, eye, LONGEST, |what, _| s.progress(75, what));
        }
    }

    /// The map's model collision, read ahead in the background
    /// (`warm_level_collision`): F5 finds it read.
    pub(crate) fn warm_collision(&self) {
        fio_sim::model_cache::warm(
            self.root.clone(),
            fio_sim::model_cache::Want::of_world(&self.ed.world),
        );
    }

    /// The map is on the screen: load what nothing on it needed. The pictures
    /// and models of what is far away, those Play wants at any moment, the
    /// screens and collision of the models; and look for missing files.
    pub(crate) fn load_rest(&mut self) {
        if !std::mem::take(&mut self.rest_waits) {
            return;
        }
        self.rest_since = Some(Instant::now());
        self.scene
            .load_rest(&self.ed.world, self.ui.settings.prefs.preload_assets);
        self.warm_waits = true;
        self.scan_missing_files();
    }

    /// Read ahead the models' screens and collision, which nobody sees: after
    /// the pictures and models ([`App::rest_has_come`]), whose threads it
    /// shares, or as Play starts ([`App::rest_for_play`]).
    fn warm_rest(&mut self) {
        if std::mem::take(&mut self.warm_waits) {
            warm_screens(&self.root, self.ed.world.things.props.iter());
            self.warm_collision();
        }
    }

    /// Note when the last of it has come.
    pub(crate) fn rest_has_come(&mut self) {
        if let Some(since) = self.rest_since.filter(|_| !self.scene.arriving()) {
            self.rest_since = None;
            crate::splash::all_here(since);
            self.warm_rest();
        }
    }

    /// Play starts: what was left for later is wanted now. Whoever is so
    /// quick waits for it as they would have for the map, under the same
    /// panel, and Play stands still meanwhile.
    pub(crate) fn rest_for_play(&mut self) {
        self.load_rest();
        self.warm_rest();
        let waits = self.rest_since.is_some()
            && self.loading.is_none()
            && self.ui.settings.prefs.preload_assets;
        if waits && self.scene.waiting().is_some() {
            let stage = Arc::new(Mutex::new("Loading".to_string()));
            let name = self
                .ed
                .path
                .as_deref()
                .and_then(Path::file_name)
                .map_or("the map".into(), |n| n.to_string_lossy().into_owned());
            self.loading = Some(Loading {
                name,
                stage,
                since: Instant::now(),
                rx: channel().1,
                read: None,
                what: None,
            });
        }
    }

    /// `[Appearance]`: what each player looks like.
    pub(crate) fn player_looks(&self) -> [fio_app::monster_looks::Look; 2] {
        let text = self.ui.settings.read_text();
        [0, 1].map(|p| fio_app::monster_looks::Look::from_ini(&text, p))
    }

    /// Open `source`: at once in a test or a scripted run (false: it could
    /// not be), else on a worker, the rest following in [`App::poll_loading`].
    pub(crate) fn load(&mut self, source: Source, then: Then) -> bool {
        self.load_level(source, then, None)
    }

    /// What is being read is not wanted any more.
    pub(crate) fn drop_loading(&mut self) {
        self.loading = None;
    }

    /// [`App::load`]; `whole`: the level itself, `source` being what it is of.
    pub(crate) fn load_level(&mut self, source: Source, then: Then, whole: Option<fio_json::Value>) -> bool {
        if self.loading.is_some() {
            return false;
        }
        let (mut source, mut then) = (source, then);
        if !matches!(then, Then::Open | Then::Match | Then::Shared) {
            // (Who is in must have the same map. It goes on when they have.)
            match self.net_lets(Go::Load(source, then)) {
                Some(Go::Load(s, t)) => (source, then) = (s, t),
                _ => return true,
            }
            self.hold_others(&source.name());
        }
        self.sim_home();
        let code = self.code_to_prepare(&source, &then);
        let editors = matches!(&source, Source::Guest(_, g) if g.of_the_editor());
        let level = match whole {
            Some(level) => Some(Level::Whole(level)),
            None => editors.then(|| Level::Editors(self.editors_level())),
        };
        if self.window.is_none() || self.opts.max_frames.is_some() {
            let read = read(&source, level, &self.root, |_| {});
            if let Some(home) = code.filter(|_| read.is_ok()) {
                self.game_code.cache.prepare(&home);
            }
            return self.loaded(read, source, then);
        }
        let stage = Arc::new(Mutex::new("Reading the map".to_string()));
        let (tx, rx) = channel();
        let (at, from, root, ctx) = (
            stage.clone(),
            source.clone(),
            self.root.clone(),
            self.egui_ctx.clone(),
        );
        let cache = self.game_code.cache.clone();
        let spawned = std::thread::Builder::new()
            .name("fio-load".into())
            .spawn(move || {
                let read = read(&from, level, &root, |s| *at.lock().unwrap() = s);
                if let Some(home) = code.filter(|_| read.is_ok()) {
                    *at.lock().unwrap() = "Preparing the game's code".into();
                    cache.prepare(&home);
                }
                let _ = tx.send(read);
                ctx.request_repaint();
            });
        if let Err(e) = spawned {
            self.say(ToastLevel::Error, format!("Failed to load world: {e}"));
            return false;
        }
        self.clear_play_input();
        self.loading = Some(Loading {
            name: source.name(),
            stage,
            since: Instant::now(),
            rx,
            read: None,
            what: Some((source, then)),
        });
        self.request_redraw();
        true
    }

    /// Once a frame. A map that took a while has "Refreshing the editor"
    /// drawn before the editor takes it up, on this thread.
    pub(crate) fn poll_loading(&mut self) {
        let Some(l) = self.loading.as_mut() else {
            return;
        };
        if l.what.is_none() {
            // Taken up: its pictures and models are still coming. (Not for
            // ever: what never comes is drawn as missing.)
            match self.scene.waiting().filter(|_| l.since.elapsed() < LONGEST) {
                Some((what, _)) => *l.stage.lock().unwrap() = what,
                None => {
                    self.loading = None;
                    self.last = Instant::now();
                }
            }
            self.request_redraw();
            return;
        }
        if l.read.is_none() {
            l.read = match l.rx.try_recv() {
                Ok(read) => Some(read),
                Err(TryRecvError::Disconnected) => Some(Err("the map could not be read".into())),
                Err(TryRecvError::Empty) => return,
            };
            if l.since.elapsed() >= PATIENCE && matches!(l.read, Some(Ok(_))) {
                *l.stage.lock().unwrap() = format!("Building {}", ed_counts(l.read.as_ref()));
                self.request_redraw();
                return;
            }
        }
        let Some(mut l) = self.loading.take() else {
            return;
        };
        if let (Some(read), Some((source, then))) = (l.read.take(), l.what.take()) {
            if self.loaded(read, source, then)
                && self.ui.settings.prefs.preload_assets
                && self.scene.waiting().is_some()
            {
                self.loading = Some(l);
            }
        }
        // No tick makes up for the wait.
        self.last = Instant::now();
        self.request_redraw();
    }

    /// The map is read, or is not one.
    fn loaded(&mut self, read: Read, source: Source, then: Then) -> bool {
        let ed = match read {
            Ok(ed) => ed,
            Err(e) => {
                let text = format!("Failed to load world: {e}");
                self.ui.console.log("Error", text.clone());
                self.say(ToastLevel::Error, text);
                if matches!(then, Then::Shared) {
                    self.shared_failed("the map could not be read");
                    return false;
                }
                if self.playing() {
                    self.over_the_game("That map could not be read");
                }
                return false;
            }
        };
        match then {
            Then::Level { spawn, from_game } => {
                let name = source.name();
                self.go_to_level(ed, Some(source), name, &spawn, from_game)
            }
            Then::Match => self.own_match_read(ed, &source),
            Then::Shared => self.shared_read(ed, &source),
            Then::Open => {
                self.take_up(ed, &source, true);
                true
            }
            Then::Package => {
                self.take_up(ed, &source, true);
                self.start_package();
                true
            }
            Then::Save(save) if save.in_play() => self.go_to_save(ed, &source, save),
            Then::Save(save) => {
                self.take_up(ed, &source, true);
                self.play_save(save, true);
                true
            }
        }
    }

    /// A load in Play of a game, whose save was made in another world of
    /// it: Play goes on there. (Unsaved edits are kept, as by a level
    /// change; what was to follow the load still does.)
    fn go_to_save(&mut self, ed: Editor, source: &Source, save: ReadSave) -> bool {
        if fio_sim::session::pick_start(&ed.world).is_none() {
            self.log(
                "Error",
                format!("Load failed: '{}' has no Player Start", source.name()),
            );
            return false;
        }
        let held = self.saves.take_held();
        let two = self.session.as_ref().is_some_and(|s| s.players.len() > 1);
        let view = self.view_hold.take();
        let same = self.match_goes_on(Some(source));
        if self.playing() {
            self.stop_to_go_to(Some(source));
        }
        if !same && !self.untouched_generated() {
            self.keep_unsaved_work();
        }
        self.take_up(ed, source, !save.by_map());
        self.play_save(save, true);
        if !self.playing() {
            self.own_match_over();
        }
        if two && self.playing() {
            self.toggle_split_screen();
        }
        self.view_goes_on(view);
        self.saves.hold_again(held);
        true
    }

    /// `chosen`: by the user, not by a map.
    fn take_up(&mut self, ed: Editor, source: &Source, chosen: bool) {
        if self.playing() {
            self.toggle_play();
        }
        self.settle_package(source);
        self.ed = ed;
        self.after_load();
        self.let_go_of_code();
        match source {
            Source::File(path) => {
                if chosen {
                    self.note_recent(path);
                }
                self.ui.status = format!("Opened {}", path.display());
            }
            Source::Package(session, _) | Source::Guest(session, _) => self.ui.status = format!("Opened {}", session.title),
        }
    }

    /// The panel, over a window that is taking no input.
    pub(crate) fn loading_panel(&self, ctx: &egui::Context) {
        let Some(l) = &self.loading else { return };
        ctx.request_repaint_after(BEAT);
        if l.since.elapsed() < PATIENCE {
            ctx.request_repaint_after(PATIENCE - l.since.elapsed());
            return;
        }
        let window = ctx.content_rect();
        let size = vec2(
            400.0f32.min((window.width() - 24.0).max(160.0)),
            92.0f32.min((window.height() - 24.0).max(60.0)),
        );
        let panel = Rect::from_center_size(self.loading_at(window, size), size);
        let p = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Debug,
            egui::Id::unique("loading"),
        ));
        p.rect(
            panel,
            0.0,
            Color32::from_rgba_unmultiplied(24, 24, 28, 245),
            Stroke::new(1.0, Color32::from_rgb(85, 85, 90)),
            StrokeKind::Inside,
        );
        let line = |y: f32, text: &str, f: FontId, colour| {
            let mut job = egui::text::LayoutJob::simple_singleline(text.into(), f, colour);
            job.wrap = egui::text::TextWrapping::truncate_at_width(size.x - 24.0);
            let g = p.layout_job(job);
            p.galley(
                pos2(panel.center().x - g.size().x * 0.5, y - g.size().y * 0.5),
                g,
                colour,
            );
        };
        let bold = FontId::new(15.0, egui::FontFamily::Name("bold".into()));
        let known = ctx.fonts(|f| f.definitions().families.contains_key(&bold.family));
        let title = if known {
            bold
        } else {
            FontId::proportional(15.0)
        };
        let mid = panel.center().y + 2.0;
        line(
            mid - 22.0,
            &format!("Loading {}", l.name),
            title,
            Color32::from_rgb(240, 236, 230),
        );
        line(
            mid + 21.0,
            &l.stage.lock().unwrap(),
            FontId::proportional(13.0),
            Color32::from_rgb(190, 188, 184),
        );
        let track = Rect::from_min_size(pos2(panel.min.x + 22.0, mid), vec2(size.x - 44.0, 2.0));
        p.rect_filled(track, 0.0, Color32::from_rgb(70, 70, 76));
        let (a, b) = throbber_span(l.since.elapsed().as_secs_f32(), track.width());
        let at = Rect::from_min_max(
            pos2(track.min.x + a, mid - 0.5),
            pos2(track.min.x + b, mid + 2.5),
        );
        p.rect_filled(at, 0.0, Color32::from_rgb(240, 128, 0));
    }

    /// Whether `ev` is kept from everything while a map loads: what would
    /// edit, or open something else.
    pub(crate) fn loading_takes(&self, ev: &winit::event::WindowEvent) -> bool {
        use winit::event::{ElementState::Pressed, WindowEvent as W};
        self.loading.is_some()
            && match ev {
                W::KeyboardInput { event, .. } => event.state == Pressed,
                W::MouseInput { state, .. } => *state == Pressed,
                W::MouseWheel { .. } | W::Ime(_) | W::DroppedFile(_) => true,
                _ => false,
            }
    }
}

/// `throbber_span`: where the line is on a track `width` long, `seconds`
/// after it started: there and back, eased at the turns.
fn throbber_span(seconds: f32, width: f32) -> (f32, f32) {
    let phase = (seconds / 1.6).fract();
    let travel = 1.0 - (2.0 * phase - 1.0).abs();
    let travel = travel * travel * (3.0 - 2.0 * travel);
    let line = width * 0.28;
    let start = (width - line) * travel;
    (start, start + line)
}

#[cfg(test)]
mod tests {
    use super::throbber_span;

    #[test]
    fn the_line_goes_there_and_back() {
        assert_eq!(throbber_span(0.0, 100.0), (0.0, 28.0));
        assert_eq!(throbber_span(0.8, 100.0), (72.0, 100.0));
        assert_eq!(throbber_span(0.4, 100.0), (36.0, 64.0));
        assert!(throbber_span(1.59, 100.0).0 < 0.1);
    }
}
